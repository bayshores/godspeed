//! The dialog shell: a card centred on the dimmed page, under its title and close key. Open, it
//! holds the keys: Tab goes round its own controls, Esc, the close key or a press on the dim closes
//! it, and the keys go back where they were. The card comes in with the look's dialog move,
//! rising as the dim fades in, and leaves with its leave; under reduced motion both are a fade.
//! GPUI Base's unstyled dialog gives the trap, Esc and the press on the dim; the look and the
//! moves are drawn here.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Dialog;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, FocusHandle, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, anchored, deferred, div, point, px};

use super::pixel::{self, SHEET_STEP};
use super::pixel_icon::PixelGlyph;
use super::words::{Role, Words};
use super::{keys, reg};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

/// Where GPUI Base draws an open dialog among the things drawn over the page, so a leaving one
/// stays there.
const LAYER: usize = 10;

/// An open dialog, from the moment it opened to the end of its leave.
#[derive(Clone)]
pub(crate) struct Open {
	keys: FocusHandle,
	/// Where the keys were when it opened.
	back_to: FocusHandle,
	opened: Moment,
	closing: Option<Moment>,
}

impl Open {
	/// Opens taking the keys, which go back to `back_to` as it closes.
	pub(crate) fn new(back_to: FocusHandle, window: &mut Window, cx: &mut App) -> Open {
		let keys = cx.focus_handle();
		window.focus(&keys, cx);
		Open { keys, back_to, opened: Moment::now(cx), closing: None }
	}

	/// Starts its leave and gives the keys back; a second close does nothing more.
	pub(crate) fn close(&mut self, window: &mut Window, cx: &mut App) {
		if self.closing.is_none() {
			self.closing = Some(Moment::now(cx));
			window.focus(&self.back_to, cx);
		}
	}

	pub(crate) fn closing(&self) -> bool {
		self.closing.is_some()
	}

	/// Whether its leave has ended, so nothing of it is drawn.
	pub(crate) fn gone(&self, window: &mut Window, cx: &App) -> bool {
		self.closing.is_some_and(|closing| closing.at(cx.look().moves.dialog.leave, Duration::ZERO, Travel::Tone, window, cx) >= 1.)
	}
}

/// How wide a card that is `most` wide at most is in this window: the window's width less its
/// margins, where that is less.
pub(crate) fn width(most: Pixels, window: &Window, cx: &App) -> Pixels {
	most.min(window.viewport_size().width - cx.look().tokens.dialog.margin * 2.)
}

/// What a dialog shows: its name in test ids, its title, how wide its card is (`width`), and what
/// is under the title.
pub(crate) struct Card {
	pub(crate) name: &'static str,
	pub(crate) title: SharedString,
	pub(crate) width: Pixels,
	pub(crate) body: AnyElement,
}

/// `card` over the dimmed page while `open` is drawn. `close` runs on Esc, on the close key and on
/// a press on the dim. Leaving, it takes no keys and no presses, so the page under it is the
/// learner's again at once.
pub(crate) fn draw(open: &Open, card: Card, close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	draw_with(open, card, true, close, window, cx)
}

/// Exact words shared with today's app for the "Ask first" dialogs on a space.
pub(crate) const CANCEL: &str = "Cancel";
pub(crate) const CLOSE_SPACE_ACTION: &str = "Close space";
pub(crate) const DELETE_SPACE_ACTION: &str = "Delete space";
pub(crate) const DELETE_SPACE_BODY: &str = "This permanently removes the space, all its lessons, its copied files, and its knowledge graph. A linked folder on your computer is not touched. This cannot be undone.";
pub(crate) const CLOSE_SPACE_BODY: &str = "Closing hides the space from your sidebar without deleting anything. You can reopen it later from Add a space.";

/// What an "Ask first" confirmation dialog shows on the dialog shell: a title, one sentence, a quiet
/// Cancel and the action's key (red for a delete), with an optional error line and single-send busy
/// state while the save is out.
pub(crate) struct AskFirst {
	pub(crate) name: &'static str,
	pub(crate) title: SharedString,
	pub(crate) body: SharedString,
	pub(crate) action: SharedString,
	pub(crate) danger: bool,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

/// Draws an "Ask first" confirmation dialog on the dialog shell at the look's standard dialog width.
/// While `ask.busy` is true, Cancel, Esc, the dim and a second press on the action key send nothing.
pub(crate) fn ask_first(
	open: &Open,
	ask: AskFirst,
	cancel: impl Fn(&mut Window, &mut App) + 'static,
	confirm: impl Fn(&mut Window, &mut App) + 'static,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let card_width = width(tokens.dialog.width, window, cx);
	let cancel = Rc::new(cancel);
	let on_cancel = cancel.clone();
	let mut cancel_key = keys::quiet(ask.name, "cancel", CANCEL, cx).disabled(ask.busy);
	if !ask.busy {
		cancel_key = cancel_key.on_click(move |_, window, cx| on_cancel(window, cx));
	}
	let mut action_key = if ask.danger { keys::danger(ask.name, "confirm", ask.action, cx) } else { keys::main(ask.name, "confirm", ask.action, cx) }.pending(ask.busy);
	if !ask.busy {
		action_key = action_key.on_click(move |_, window, cx| confirm(window, cx));
	}
	let error = ask.error.map(|err| Words::new(err, Role::Ui, tokens.status.wrong).named(ask.name, "error").wraps());
	let foot = h_flex().w_full().justify_end().gap(px(8.)).pt(px(8.)).child(cancel_key).child(action_key);
	let body = v_flex()
		.w_full()
		.gap(px(12.))
		.child(Words::new(ask.body, Role::Body, tokens.text.two).named(ask.name, "body").wraps())
		.children(error)
		.child(foot)
		.into_any_element();
	let card = Card { name: ask.name, title: ask.title, width: card_width, body };
	draw_with(open, card, !ask.busy, move |window, cx| cancel(window, cx), window, cx)
}

fn draw_with(open: &Open, card: Card, closable: bool, close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let moves = cx.look().moves.dialog;
	let at = |moment: Moment, mv, travel, window: &mut Window| moment.at(mv, Duration::ZERO, travel, window, cx);
	// How much of the card shows and how far it has risen, and how dark the dim is, each 0 to 1.
	let (shown, risen, dimmed) = match open.closing {
		Some(closing) => {
			let left = 1. - at(closing, moves.leave, Travel::Tone, window);
			(left, 1. - at(closing, moves.leave, Travel::Place, window), left)
		}
		None => (at(open.opened, moves.enter, Travel::Tone, window), at(open.opened, moves.enter, Travel::Place, window), at(open.opened, moves.dim, Travel::Tone, window)),
	};
	let close = Rc::new(close);
	let tokens = &cx.look().tokens;
	let look = &tokens.dialog;
	let room = window.viewport_size();
	let on_key = close.clone();
	let mut close_key = keys::icon(card.name, "close", PixelGlyph::Close, "Close", cx).disabled(!closable);
	if closable {
		close_key = close_key.on_click(move |_, window, cx| on_key(window, cx));
	}
	let label = card.title.clone();
	let title = h_flex().w_full().items_start().gap(px(8.)).child(div().flex_1().min_w_0().child(Words::new(card.title, Role::Display, tokens.text.one).named(card.name, "title"))).child(close_key);
	let rim = (look.rim != look.fill).then_some(look.rim);
	let body = v_flex()
		.id(reg(&format!("dialog:{}", card.name)))
		.relative()
		.top(moves.rise * (1. - risen))
		.w(card.width)
		.max_h(room.height - look.margin * 2.)
		.p(look.padding)
		.gap(px(16.))
		.opacity(shown)
		.child(pixel::stepped_popup_backdrop(look.fill, rim, [SHEET_STEP; 4]))
		.child(title)
		.child(card.body)
		.test_support();
	let dim = div().size_full().bg(tokens.surface.dim.opacity(dimmed));
	if open.closing() {
		let host = div().w(room.width).h(room.height).flex().items_center().justify_center().child(div().absolute().inset_0().child(dim)).child(body);
		return deferred(anchored().position(point(px(0.), px(0.))).child(host)).with_priority(LAYER).into_any_element();
	}
	// The dim holds the page's pointer too: nothing under it lights up or takes the press.
	let on_dim = close.clone();
	let dim = dim.occlude().on_mouse_down(MouseButton::Left, move |_, window, cx| {
		cx.stop_propagation();
		if closable {
			on_dim(window, cx);
		}
	});
	Dialog::new(cx)
		.focus_handle(open.keys.clone())
		.accessibility_label(label)
		.close_on_escape(closable)
		.on_ok(|_, _, _| false)
		.backdrop(dim)
		.popup(body.occlude())
		.on_open_change(move |opened, _, window, cx| {
			if !opened && closable {
				close(window, cx);
			}
		})
		.into_any_element()
}
