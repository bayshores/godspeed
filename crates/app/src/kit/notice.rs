//! Notices: a line that rises at the window's foot, with an optional space color square and Undo
//! key, leaves by itself after a few seconds, stacks cleanly when several arrive, and always reads
//! out by its words (never an icon alone). Comes in with the look's pop move (fading in while
//! rising) and leaves with its leave; under reduced motion both are a fade.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, SharedString, Task, TestSupportExt as _, Window, anchored, deferred, div, point, px};

use super::corner_room;
use super::keys;
use super::marks::square;
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::OnAction;
use super::reg;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::tokens::Tokens;
use crate::motion::Travel;
use crate::motion::moment::Moment;

type OnDismiss = Rc<dyn Fn(u64, &mut App)>;

/// How long a notice stays before leaving by itself.
pub(crate) const NOTICE_FOR: Duration = Duration::from_secs(6);
/// Drawn over the page and under dialogs (10) and pop-ups (100).
const LAYER: usize = 5;
/// Room kept between the stack and the window's bottom and side edges.
const MARGIN: f32 = 16.;

/// What a caller hands `NoticeStack::push` to raise a notice.
pub(crate) struct NoticeSpec {
	pub(crate) space_color: Option<usize>,
	pub(crate) words: SharedString,
	pub(crate) error: bool,
	pub(crate) undo: Option<OnAction>,
}

struct Entry {
	id: u64,
	space_color: Option<usize>,
	words: SharedString,
	error: bool,
	undo: Option<OnAction>,
	shown: Moment,
	leaving: Option<Moment>,
	_timer: Task<()>,
}

/// The notices currently on screen or leaving, stacked at the window's foot.
#[derive(Default)]
pub(crate) struct NoticeStack {
	next_id: u64,
	entries: Vec<Entry>,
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
			undo: spec.undo,
			shown: Moment::now(cx),
			leaving: None,
			_timer: make_timer(id),
		});
		id
	}

	/// Starts the leave of notice `id`; a second call does nothing.
	pub(crate) fn leave(&mut self, id: u64, cx: &App) {
		if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
			entry.leaving.get_or_insert_with(|| Moment::now(cx));
		}
	}

	/// Drops notices whose leave has finished.
	fn prune(&mut self, window: &mut Window, cx: &App) {
		let leave = cx.look().moves.pop.leave;
		self.entries.retain(|entry| !entry.leaving.is_some_and(|leaving| leaving.at(leave, Duration::ZERO, Travel::Tone, window, cx) >= 1.));
	}

	/// Draws the notices that leave by themselves stacked over the corner cards that stay (`cards`) at
	/// the window's foot, or nothing while both are empty. The cards never move for a notice, and the
	/// room a page keeps under them measures the cards only.
	pub(crate) fn draw_with_cards(&mut self, cards: Vec<AnyElement>, dismiss: impl Fn(u64, &mut App) + 'static, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
		self.prune(window, cx);
		if cards.is_empty() {
			corner_room::clear(window, cx);
		}
		if cards.is_empty() && self.entries.is_empty() {
			return None;
		}
		let dismiss: OnDismiss = Rc::new(dismiss);
		let room = window.viewport_size();
		let max_w = (room.width - px(MARGIN * 2.)).max(px(200.)).min(px(560.));
		let rows: Vec<AnyElement> = self.entries.iter().map(|entry| draw_entry(entry, max_w, &dismiss, window, cx)).collect();
		let stack = (!rows.is_empty()).then(|| v_flex().id(reg("notices")).items_center().gap(px(8.)).children(rows).test_support());
		let cards = (!cards.is_empty()).then(|| v_flex().id(reg("corner-cards")).relative().items_center().gap(px(8.)).children(cards).child(corner_room::measure(px(MARGIN))).test_support());
		let slot = v_flex().id(reg("corner-slot")).items_center().gap(px(8.)).children(stack).children(cards);
		let strip_w = cx.look().tokens.size.strip_w;
		let host = div()
			.w(room.width)
			.h(room.height)
			.flex()
			.flex_col()
			.justify_end()
			.items_center()
			.pb(px(MARGIN))
			.pr(strip_w)
			.child(slot.test_support());
		Some(deferred(anchored().position(point(px(0.), px(0.))).child(host)).with_priority(LAYER).into_any_element())
	}
}

/// A notice's words: an error's red made only as light as the menu's glass needs for its floor, as a
/// menu's danger row's, so it reads on every background, wash and dark layer.
pub(crate) fn words_color(error: bool, tokens: &Tokens) -> Hsla {
	if error { tokens.panel_ink(tokens.status.wrong, tokens.menu.fill, tokens.menu.row_hover) } else { tokens.bar.ink }
}

fn draw_entry(entry: &Entry, max_w: gpui_kit::Pixels, dismiss: &OnDismiss, window: &mut Window, cx: &mut App) -> AnyElement {
	let pop = cx.look().moves.pop;
	let came = entry.shown.at(pop.enter, Duration::ZERO, Travel::Tone, window, cx);
	let near = entry.shown.at(pop.enter, Duration::ZERO, Travel::Place, window, cx);
	let left = entry.leaving.map_or(0., |leaving| leaving.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx));
	let left_place = entry.leaving.map_or(0., |leaving| leaving.at(pop.leave, Duration::ZERO, Travel::Place, window, cx));
	let opacity = came * (1. - left);
	let rise = pop.travel * (1. - near + left_place);
	let tokens = &cx.look().tokens;
	let look = &tokens.notice;
	let id = entry.id;
	let word_color = words_color(entry.error, tokens);
	let mark = entry.space_color.map(|color| square(color, cx).size(look.square));
	let words = div().flex_shrink_1().min_w_0().child(Words::new(entry.words.clone(), Role::Body, word_color).named("notice", &format!("words-{id}")).wraps());
	let undo = entry.undo.clone().map(|act| {
		let dismiss = dismiss.clone();
		let leaving = entry.leaving.is_some();
		let mut key = keys::Key::new(super::ctl("notice", &format!("undo-{id}")), keys::KeyKind::Tile)
			.h(tokens.size.small_key)
			.px(px(10.))
			.child(Words::new("Undo", Role::Key, tokens.bar.ink).named("notice", &format!("undo-{id}")));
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
		let leaving = entry.leaving.is_some();
		let mut key = keys::Key::new(super::ctl("notice", &format!("close-{id}")), keys::KeyKind::Bar)
			.size(tokens.size.small_key)
			.justify_center()
			.tip("Close")
			.child(PixelIcon::new(PixelGlyph::Close).color(tokens.text.two));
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
		.py(px(6.))
		.gap(px(10.))
		.items_center()
		.rounded(look.radius)
		.opacity(opacity)
		.child(pixel::popup_backdrop(tokens.menu.fill, cx))
		.children(mark)
		.child(words)
		.children(undo)
		.child(close)
		.test_support();
	if entry.leaving.is_some() { card.into_any_element() } else { card.occlude().into_any_element() }
}
