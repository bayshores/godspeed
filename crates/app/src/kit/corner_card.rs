//! The one way a corner card is made (`kit/notice.rs` stands it in the window's bottom right
//! corner): glass-spec 2b (window background inside, panel glass, rim, radius 22), the look's card
//! width and the card's padding on every side, so its title, its rows' words and its keys start at
//! one left edge. A pressable row reaches out past its words into the padding, never in from the
//! edge. Its keys stand on one row under its words at label width; a variable-name key truncates on
//! one line where it would push its neighbor off the row.
//!
//! Where the whole card would lie over the page, it rests as its title alone: one compact row
//! matching the notice pill's height, with a trailing upward chevron showing it opens, pressed
//! anywhere to grow the whole card (with a `×` close key in its head). Opening grows the glass from
//! the row to the card with the title riding in its top left corner, and the card's words and keys
//! come in once it has grown; closing runs it backwards.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, Pixels, SharedString, Size, Stateful, TestSupportExt as _, Window, div, px};

use super::dialog;
use super::keys::{self, Key, KeyKind};
use super::notice::{GAP, MARGIN};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::popup::OnAction;
use super::words::{Role, TipPlace, Words};
use super::{ctl, reg};
use crate::look::ActiveLook as _;

/// How far a pressable row of a card reaches out past its words on each side.
pub(crate) const ROW_REACH: Pixels = px(8.);
/// Right padding beside the title row's trailing expand chevron.
const TITLE_RIGHT_PAD: f32 = 12.;
/// Size of the title row's trailing expand chevron.
const TITLE_CHEVRON: f32 = 16.;
/// Gap between the title row's text and its trailing expand chevron.
const TITLE_CHEVRON_GAP: f32 = 8.;
/// Space reserved at the title row's right end for its gap, expand chevron, and right padding.
#[cfg(all(test, target_os = "macos"))]
pub(crate) const TITLE_RIGHT_RESERVE: f32 = TITLE_RIGHT_PAD + TITLE_CHEVRON + TITLE_CHEVRON_GAP;

/// What the title row's parts are named: its region, its key and its words.
const TITLE: &str = "corner-title";

/// A corner card as drawn: its title, which rests alone in the title row, and the whole card.
pub(crate) struct Drawn {
	pub(crate) title: SharedString,
	pub(crate) card: AnyElement,
}

/// A corner card named `name`, to hold its words and then its row of keys. The corner draws the
/// glass under it.
pub(crate) fn card(name: &str, cx: &App) -> Stateful<Div> {
	let tokens = &cx.look().tokens;
	v_flex().id(reg(name)).relative().w(tokens.card.width).p(tokens.card.padding).gap(px(8.))
}

/// The most height a card may take in the window: from its foot to under the top bar, less the room
/// of one notice, which stacks over the card in a narrow window. A card with a list that grows takes
/// it as its limit and scrolls the list.
pub(crate) fn most_height(window: &Window, cx: &App) -> Pixels {
	let notice = cx.look().tokens.size.title_row + px(GAP);
	window.viewport_size().height - dialog::bar_height(cx) - px(MARGIN * 2.) - notice
}

/// A card's head: its title at the section size, with the `×` close key at its right end when
/// `on_close` is given (as on a card grown from its title row).
pub(crate) fn head(page: &str, title: SharedString, on_close: Option<OnAction>, cx: &App) -> AnyElement {
	let bar = &cx.look().tokens.bar;
	let words = Words::new(title, Role::Section, bar.ink).named(page, "title").wraps();
	let Some(on_close) = on_close else {
		return words.into_any_element();
	};
	let close = keys::close("corner-card", "close", cx).on_click(move |_, window, cx| on_close(window, cx));
	h_flex()
		.w_full()
		.items_start()
		.justify_between()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(words))
		.child(close)
		.into_any_element()
}

/// A pressable row of a card, such as a deadline to tick: what it holds starts at the card's left
/// edge with the title, and the room it is pressed in reaches out past that on each side.
pub(crate) fn row(key: Key) -> Key {
	key.list_row().mx(-ROW_REACH).px(ROW_REACH)
}

/// A card's key with `words`, named `ctl:<page>:<thing>`: a single-line glass tile key at label
/// width, never stretched across the card.
pub(crate) fn key(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Tile)
		.aria_label(words.clone())
		.h(tokens.size.key)
		.px(tokens.space.key_side)
		.child(Words::new(words, Role::Key, tokens.text.one).named(page, thing))
}

/// A card's key whose label may include a long user-chosen name (such as a teacher's name): stays
/// label-width when short, and truncates cleanly on one line with a full-text tooltip where it
/// would otherwise stretch across the card or push a sibling key onto a second row.
pub(crate) fn fit_key(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Tile)
		.aria_label(words.clone())
		.cut_tip(words.clone(), format!("{page}:{thing}"), TipPlace::Default)
		.h(tokens.size.key)
		.flex_shrink_1()
		.min_w_0()
		.px(tokens.space.key_side)
		.child(Words::new(words, Role::Key, tokens.text.one).named(page, thing).cut().publish_cut())
}

/// A card's keys, on one row from its words' left edge.
pub(crate) fn keys(keys: impl IntoIterator<Item = impl IntoElement>) -> Div {
	h_flex().w_full().gap(px(8.)).pt(px(4.)).children(keys)
}

/// The card's glass, laid under what stands in the corner: glass-spec 2b (window background inside,
/// panel glass, rim, radius 22).
fn glass(cx: &App) -> AnyElement {
	super::glass::over_words(cx.look().tokens.glass.panel)
}

fn title_words(title: SharedString, cx: &App) -> Words {
	let tokens = &cx.look().tokens;
	Words::new(title, Role::Body, tokens.bar.ink).named(TITLE, "title").cut().publish_cut()
}

fn title_chevron(cx: &App) -> Div {
	div().flex_none().child(PixelIcon::new(PixelGlyph::Chevron).rotate(270).size(px(TITLE_CHEVRON)).color(cx.look().tokens.text.two))
}

/// The title row: the card's title on one single line beside a trailing upward chevron, matching
/// the foot notice pill's height and capped at `max_w`. The whole row is one key, which VoiceOver
/// reads as the title of a card that opens.
pub(crate) fn title_row(title: SharedString, max_w: Pixels, on_open: OnAction, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let face = Key::new(ctl(TITLE, "open"), KeyKind::Row)
		.aria_label(title.clone())
		.aria_expanded(false)
		.cut_tip(title.clone(), format!("{TITLE}:title"), TipPlace::Default)
		.corner(tokens.radius.raised)
		.h(tokens.size.title_row)
		.w_full()
		.min_w_0()
		.pl(tokens.card.padding)
		.pr(px(TITLE_RIGHT_PAD))
		.gap(px(TITLE_CHEVRON_GAP))
		.items_center()
		.child(div().flex_1().min_w_0().child(title_words(title, cx)))
		.child(title_chevron(cx))
		.on_click(move |_, window, cx| on_open(window, cx));
	div().id(reg(TITLE)).relative().max_w(max_w).child(glass(cx)).child(face).test_support().into_any_element()
}

/// How a corner card stands at this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Stand {
	/// The title row's size, and the whole card's.
	pub(crate) title: Size<Pixels>,
	pub(crate) whole: Size<Pixels>,
	/// The widest the title row is allowed to be on this frame.
	pub(crate) title_max_w: Pixels,
	/// How far its glass has grown from the title row to the whole card.
	pub(crate) grown: f32,
	/// How far the whole card's words and keys have come in over the grown glass.
	pub(crate) shown: f32,
}

impl Stand {
	/// How big its glass is at this frame.
	pub(crate) fn size(&self) -> Size<Pixels> {
		let mix = |a: Pixels, b: Pixels| a + (b - a) * self.grown;
		Size { width: mix(self.title.width, self.whole.width), height: mix(self.title.height, self.whole.height) }
	}
}

/// The corner card standing as `stand` says: its title row at rest, pressed with `on_open`; the
/// whole card on its glass; or on the way between, the glass at its size with the title riding in its
/// top left corner and the whole card's words and keys coming in over it once it has grown. Under
/// reduced motion the glass does not grow: the title row and the whole card dissolve into each other
/// in the corner.
pub(crate) fn face(Drawn { title, card }: Drawn, stand: Stand, on_open: Option<OnAction>, reduced: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let resting_title = stand.grown <= 0. && stand.shown <= 0.;
	if let Some(on_open) = on_open.filter(|_| resting_title) {
		return title_row(title, stand.title_max_w, on_open, cx);
	}
	if stand.grown >= 1. && stand.shown >= 1. {
		return div().relative().child(glass(cx)).child(card).into_any_element();
	}
	let whole = (stand.shown > 0.).then(|| div().absolute().left_0().top_0().opacity(stand.shown).children(reduced.then(|| glass(cx))).child(card));
	let riding = (stand.shown < 1.).then(|| {
		// While the whole card's title is fading in over this row, keep the outgoing row unnamed so
		// layout rule 2 never treats the cross-fade ghost as a second live label over the card.
		let words = if stand.shown > 0. {
			Words::new(title, Role::Body, tokens.bar.ink).cut().no_tip()
		} else {
			title_words(title, cx)
		};
		let row = h_flex()
			.w(stand.title.width)
			.h(stand.title.height)
			.pl(tokens.card.padding)
			.pr(px(TITLE_RIGHT_PAD))
			.gap(px(TITLE_CHEVRON_GAP))
			.items_center()
			.child(div().flex_1().min_w_0().child(words))
			.child(title_chevron(cx));
		if reduced {
			let row = div().relative().child(glass(cx)).child(row);
			div().absolute().right_0().bottom_0().opacity(1. - stand.shown).child(row)
		} else {
			div().absolute().left_0().top_0().opacity(1. - stand.shown).child(row)
		}
	});
	let size = stand.size();
	div().relative().w(size.width).h(size.height).children((!reduced).then(|| glass(cx))).children(riding).children(whole).into_any_element()
}
