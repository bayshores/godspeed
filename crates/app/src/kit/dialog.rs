//! The dialog shell (`.lh-sheet-wrap` + `.lh-hang` + `.lh-popup`): hangs flush down from the
//! middle of the top bar on every screen with a top bar (leaving the top bar undimmed, dimming
//! only below `--lh-bar-h` at flat 0.4 opacity), with 220 ms top-down clip reveal (110 ms exit),
//! staggered title & body, and an `× Close` quiet key.
//! Falls back to a centered rounded dialog on Onboarding where no top bar is shown.
//! Stays bar-dark (`tokens.bar.*`) on every theme including Paper light.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::{Dialog, ElementExt as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, FocusHandle, Global, Hsla, MouseButton, Pixels, SharedString, Task, TestSupportExt as _, Window, anchored, deferred, div, point, px};

use super::keys::{Key, KeyKind};
use super::pixel::{self, SHEET_STEP};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words};
use super::{ctl, reg, title_strip};
use crate::look::ActiveLook as _;
use crate::look::tokens::BAR_TWO_LINE_AT;
use crate::motion::Travel;
use crate::motion::moment::Moment;

const LAYER: usize = 10;

/// Tracks whether the active screen renders the app's top bar (false on Onboarding and standalone
/// windows without a frame, where dialogs fall back to centered placement).
#[derive(Default)]
struct TopBarState {
	has_bar: bool,
	two_lines: bool,
}

impl Global for TopBarState {}

/// Sets whether dialogs should hang flush below the top bar (`true` in normal shell, `false` on Onboarding).
pub(crate) fn set_has_top_bar(has_bar: bool, cx: &mut App) {
	if cx.try_global::<TopBarState>().is_none_or(|state| state.has_bar != has_bar) {
		let two_lines = has_bar && cx.try_global::<TopBarState>().is_some_and(|s| s.two_lines);
		cx.set_global(TopBarState { has_bar, two_lines });
	}
}

/// Records whether the current route rendered a two-line top bar on a narrow window.
pub(crate) fn set_top_bar_two_lines(two_lines: bool, cx: &mut App) {
	let has_bar = has_top_bar(cx);
	if cx.try_global::<TopBarState>().is_none_or(|state| state.two_lines != two_lines) {
		cx.set_global(TopBarState { has_bar, two_lines });
	}
}

fn has_top_bar(cx: &App) -> bool {
	cx.try_global::<TopBarState>().is_some_and(|state| state.has_bar)
}

/// The height of the top bar a layer over the whole window hangs below: zero with no bar.
pub(crate) fn bar_height(window: &Window, cx: &App) -> Pixels {
	let size = &cx.look().tokens.size;
	let Some(state) = cx.try_global::<TopBarState>() else {
		return px(0.);
	};
	if !state.has_bar {
		px(0.)
	} else if state.two_lines && window.viewport_size().width < px(BAR_TWO_LINE_AT) {
		size.bar_h_narrow
	} else {
		size.bar_h
	}
}

/// An open dialog, from the moment it opened to the end of its leave.
#[derive(Clone)]
pub(crate) struct Open {
	keys: FocusHandle,
	back_to: FocusHandle,
	opened: Moment,
	closing: Option<Moment>,
}

impl Open {
	pub(crate) fn new(back_to: FocusHandle, window: &mut Window, cx: &mut App) -> Open {
		let keys = cx.focus_handle();
		window.focus(&keys, cx);
		Open { keys, back_to, opened: Moment::now(cx), closing: None }
	}

	pub(crate) fn close(&mut self, window: &mut Window, cx: &mut App) {
		if self.closing.is_none() {
			self.closing = Some(Moment::now(cx));
			window.focus(&self.back_to, cx);
		}
	}

	/// The focus the open dialog keys from.
	pub(crate) fn keys(&self) -> FocusHandle {
		self.keys.clone()
	}

	/// How far in the dialog is shown: 0 to 1 as it comes in, back to 0 as it leaves.
	pub(crate) fn shown(&self, window: &mut Window, cx: &mut App) -> f32 {
		dialog_motion(self, window, cx).0
	}

	pub(crate) fn closing(&self) -> bool {
		self.closing.is_some()
	}

	pub(crate) fn gone(&self, window: &mut Window, cx: &App) -> bool {
		self.closing.is_some_and(|closing| closing.at(cx.look().moves.dialog.leave, Duration::ZERO, Travel::Tone, window, cx) >= 1.)
	}
}

/// Shared modal dialog slot with busy state, inline error, and in-flight async task.
pub(crate) struct Modal<K> {
	pub(crate) open: Open,
	pub(crate) kind: K,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
	pub(crate) _task: Task<()>,
}

impl<K> Modal<K> {
	pub(crate) fn new(open: Open, kind: K, task: Task<()>) -> Self {
		Self { open, kind, busy: false, error: None, _task: task }
	}

	pub(crate) fn prune_slot(slot: &mut Option<Self>, window: &mut Window, cx: &App) {
		if slot.as_ref().is_some_and(|m| m.open.gone(window, cx)) {
			*slot = None;
		}
	}

	pub(crate) fn close_slot(slot: &mut Option<Self>, window: &mut Window, cx: &mut App) -> bool {
		if let Some(modal) = slot
			&& !modal.busy
		{
			modal.open.close(window, cx);
			return true;
		}
		false
	}
}

pub(crate) fn width(most: Pixels, window: &Window, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let side = tokens.dialog.margin.max(tokens.size.strip_w + px(8.));
	most.min((window.viewport_size().width - side * 2.).max(px(280.)))
}

pub(crate) struct Card {
	pub(crate) name: &'static str,
	pub(crate) title: SharedString,
	pub(crate) width: Pixels,
	pub(crate) body: AnyElement,
}

/// Bar-dark quiet key for use inside dialogs and pop-up cards (high contrast on Graphite & Paper).
pub(crate) fn quiet_key(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	quiet_key_in(page, thing, words, cx.look().tokens.bar.ink, cx)
}

fn quiet_key_in(page: &str, thing: &str, words: impl Into<SharedString>, ink: Hsla, cx: &App) -> Key {
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Bar).aria_label(words.clone()).h(cx.look().tokens.size.key).px(px(12.)).child(Words::new(words, Role::Key, ink).named(page, thing))
}

/// The plate key inside dialogs and pop-up cards, in the bar's ink.
pub(crate) fn plain_key(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::OnPopup).aria_label(words.clone()).h(tokens.size.key).px(px(18.)).child(Words::new(words, Role::Key, tokens.bar.ink).named(page, thing))
}

/// The one main tile key in a non-space-scoped dialog or pop-up card (neutral elevated plate, never white).
pub(crate) fn main_key(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::MainOnPopup).aria_label(words.clone()).h(tokens.size.key).px(px(18.)).child(Words::new(words, Role::MainKey, tokens.bar.ink).named(page, thing))
}

/// A red confirmation tile key in a dialog or pop-up card.
pub(crate) fn danger_key(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::DangerOnPopup).aria_label(words.clone()).h(tokens.size.key).px(px(18.)).child(Words::new(words, Role::MainKey, tokens.bar.fill).named(page, thing))
}

/// Bar-dark icon key for use inside dialogs and pop-up cards.
pub(crate) fn icon_key(page: &str, thing: &str, glyph: PixelGlyph, tip: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Bar)
		.size(tokens.size.bar_key)
		.justify_center()
		.tip(tip)
		.child(PixelIcon::new(glyph).color(tokens.bar.muted))
}

pub(crate) fn draw(open: &Open, card: Card, close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	draw_with(open, card, true, close, window, cx)
}

pub(crate) const CANCEL: &str = "Cancel";
pub(crate) const DELETE_SPACE_ACTION: &str = "Delete space";
pub(crate) const DELETE_SPACE_BODY: &str = "This permanently removes the space, all its lessons, its copied files, and its knowledge graph. A linked folder on your computer is not touched. This cannot be undone.";

/// A dialog foot that asks before something is lost, as Tauri's `FootQuestion` does: the question
/// with an optional note, the way back, and the red way on. `quiet` draws the way on as a red word
/// (throwing away typed text); without it the way on is the danger tile (deleting something).
pub(crate) struct FootQuestion {
	pub(crate) page: &'static str,
	/// Names the foot (`reg("page:ask")`) and its keys (`ask-keep`, `ask-go`).
	pub(crate) ask: &'static str,
	pub(crate) line: SharedString,
	pub(crate) note: Option<SharedString>,
	pub(crate) keep: &'static str,
	pub(crate) go: &'static str,
	pub(crate) quiet: bool,
	pub(crate) busy: bool,
}

pub(crate) fn foot_question(q: FootQuestion, keep: impl Fn(&mut Window, &mut App) + 'static, go: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	// It rises in from when it is first drawn, as Tauri's `.lh-rise` does. Reduced motion turns
	// that off whole, so the fade travels as a place does and is skipped with the rise.
	let asked = Moment::first_drawn(ElementId::Name(format!("rise:{}:{}", q.page, q.ask).into()), window, cx);
	let rise = cx.look().moves.rise;
	let risen = asked.at(rise.enter, Duration::ZERO, Travel::Place, window, cx);
	let bar = cx.look().tokens.bar;
	let (keep_thing, go_thing) = (format!("{}-keep", q.ask), format!("{}-go", q.ask));
	let mut keep_key = plain_key(q.page, &keep_thing, q.keep, cx).disabled(q.busy);
	let go_key = if q.quiet { quiet_key_in(q.page, &go_thing, q.go, bar.wrong, cx) } else { danger_key(q.page, &go_thing, q.go, cx) };
	let mut go_key = go_key.disabled(q.busy);
	if !q.busy {
		keep_key = keep_key.on_click(move |_, window, cx| keep(window, cx));
		go_key = go_key.on_click(move |_, window, cx| go(window, cx));
	}
	let note = q.note.map(|note| Words::new(note, Role::Ui, bar.muted).named(q.page, &format!("{}-note", q.ask)).wraps());
	let words = v_flex()
		.flex_1()
		.flex_basis(px(200.))
		.min_w_0()
		.gap(px(1.))
		.child(Words::new(q.line, Role::Ui, bar.ink).named(q.page, &format!("{}-line", q.ask)).wraps())
		.children(note);
	h_flex()
		.id(reg(&format!("{}:{}", q.page, q.ask)))
		.w_full()
		.min_w_0()
		.flex_wrap()
		.items_center()
		.gap(px(10.))
		.relative()
		.top(rise.by * (1. - risen))
		.opacity(risen)
		.child(words)
		.child(keep_key)
		.child(go_key)
		.test_support()
		.into_any_element()
}

pub(crate) struct AskFirst {
	pub(crate) name: &'static str,
	pub(crate) title: SharedString,
	pub(crate) body: SharedString,
	pub(crate) action: SharedString,
	pub(crate) danger: bool,
	pub(crate) busy: bool,
	pub(crate) error: Option<SharedString>,
}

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
	let mut cancel_key = plain_key(ask.name, "cancel", CANCEL, cx).disabled(ask.busy);
	if !ask.busy {
		cancel_key = cancel_key.on_click(move |_, window, cx| on_cancel(window, cx));
	}
	let mut action_key = if ask.danger { danger_key(ask.name, "confirm", ask.action, cx) } else { main_key(ask.name, "confirm", ask.action, cx) }.pending(ask.busy);
	if !ask.busy {
		action_key = action_key.on_click(move |_, window, cx| confirm(window, cx));
	}
	let error = ask.error.map(|err| Words::new(err, Role::Ui, tokens.bar.wrong).named(ask.name, "error").wraps());
	let foot = h_flex().w_full().justify_end().gap(px(8.)).pt(px(8.)).child(cancel_key).child(action_key);
	let body = v_flex()
		.w_full()
		.gap(px(12.))
		.child(Words::new(ask.body, Role::Body, tokens.bar.muted).named(ask.name, "body").wraps())
		.children(error)
		.child(foot)
		.into_any_element();
	let card = Card { name: ask.name, title: ask.title, width: card_width, body };
	draw_with(open, card, !ask.busy, move |window, cx| cancel(window, cx), window, cx)
}

fn stagger_child(open: &Open, index: usize, window: &mut Window, cx: &App) -> (f32, Pixels) {
	let moves = &cx.look().moves;
	if let Some(closing) = open.closing {
		let left = closing.at(moves.dialog.leave, Duration::ZERO, Travel::Tone, window, cx);
		return (1. - left, px(0.));
	}
	let delay = Duration::from_millis(50 + 28 * (index as u64));
	let op = open.opened.at(moves.pop.enter, delay, Travel::Tone, window, cx);
	let slide = open.opened.at(moves.pop.enter, delay, Travel::Place, window, cx);
	(op, px(-8. * (1. - slide)))
}

fn wrap_dialog_popup(
	name: &'static str,
	card_box: AnyElement,
	(hang, card_width): (bool, Pixels),
	(reveal, opacity, measured): (f32, f32, Option<Pixels>),
) -> AnyElement {
	if !hang {
		return div().occlude().child(card_box).into_any_element();
	}
	let clipped = if reveal < 0.999 {
		let h = measured.unwrap_or(px(280.)) * reveal;
		div().id(reg(&format!("dialog:{name}"))).w(card_width).h(h).overflow_hidden().opacity(opacity).child(card_box).test_support()
	} else {
		div().id(reg(&format!("dialog:{name}"))).w(card_width).opacity(opacity).child(card_box).test_support()
	};
	div().relative().occlude().child(clipped).into_any_element()
}

fn dialog_motion(open: &Open, window: &mut Window, cx: &mut App) -> (f32, f32, f32) {
	let moves = cx.look().moves.dialog;
	let at = |moment: Moment, mv, travel, window: &mut Window| moment.at(mv, Duration::ZERO, travel, window, cx);
	match open.closing {
		Some(closing) => {
			let left_tone = 1. - at(closing, moves.leave, Travel::Tone, window);
			let left_place = 1. - at(closing, moves.leave, Travel::Place, window);
			(left_tone, left_place, left_tone)
		}
		None => (
			at(open.opened, moves.enter, Travel::Tone, window),
			at(open.opened, moves.enter, Travel::Place, window),
			at(open.opened, moves.dim, Travel::Tone, window),
		),
	}
}

fn closing_host(room: gpui_kit::Size<Pixels>, hang: bool, bar_h: Pixels, dim_surface: gpui_kit::Div, popup_el: AnyElement) -> AnyElement {
	let host = div()
		.w(room.width)
		.h(room.height)
		.flex()
		.justify_center()
		.when(hang, |el| el.items_start().pt(bar_h))
		.when(!hang, |el| el.items_center())
		.child(div().absolute().inset_0().child(dim_surface))
		.child(crate::motion::inert(div().child(popup_el)));
	deferred(anchored().position(point(px(0.), px(0.))).child(host)).with_priority(LAYER).into_any_element()
}

/// `draw`, with the close key held while `closable` is false (as a busy dialog holds it).
pub(crate) fn draw_with(open: &Open, card: Card, closable: bool, close: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) -> AnyElement {
	let rise = cx.look().moves.dialog.rise;
	let (shown, reveal, dimmed) = dialog_motion(open, window, cx);
	let hang = has_top_bar(cx);
	let room = window.viewport_size();
	let bar_h = bar_height(window, cx);
	let (look_fill, look_rim, look_padding, look_margin, bar_ink, bar_muted, dim_base, small_key) = {
		let tokens = &cx.look().tokens;
		(tokens.dialog.fill, tokens.dialog.rim, tokens.dialog.padding, tokens.dialog.margin, tokens.bar.ink, tokens.bar.muted, tokens.surface.dim, tokens.size.small_key)
	};
	let close = Rc::new(close);
	let on_key = close.clone();
	let mut close_key = Key::new(ctl(card.name, "close"), KeyKind::Bar)
		.h(small_key)
		.px(px(10.))
		.gap(px(6.))
		.disabled(!closable)
		.child(PixelIcon::new(PixelGlyph::Close).color(bar_muted))
		.child(Words::new("Close", Role::Key, bar_ink));
	if closable {
		close_key = close_key.on_click(move |_, window, cx| on_key(window, cx));
	}
	let (title_op, title_dy) = stagger_child(open, 0, window, cx);
	let (body_op, body_dy) = stagger_child(open, 1, window, cx);
	let label = card.title.clone();
	let title = h_flex()
		.relative()
		.top(title_dy)
		.opacity(title_op)
		.w_full()
		.items_start()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(card.title, Role::Display, bar_ink).named(card.name, "title")))
		.child(close_key);
	let inner_body = div().relative().top(body_dy).opacity(body_op).w_full().child(card.body);
	let corners = if hang { [0., 0., SHEET_STEP, SHEET_STEP] } else { [SHEET_STEP; 4] };
	let rim = (!hang && look_rim != look_fill).then_some(look_rim);
	let max_h = if hang { (room.height - bar_h - look_margin).max(px(160.)) } else { (room.height - look_margin * 2.).max(px(160.)) };
	let full_h = window.use_keyed_state(ElementId::Name(format!("dialog-h:{}", card.name).into()), cx, |_, _| Rc::new(Cell::new(None::<Pixels>))).read(cx).clone();
	let measured = full_h.get();
	let hang_reveal = if hang && open.closing() && cx.reduce_motion() { 1. } else { reveal };
	let hang_opacity = if hang && open.closing() && cx.reduce_motion() { shown } else { 1. };
	let card_box = v_flex()
		.relative()
		.w(card.width)
		.max_h(max_h)
		.p(look_padding)
		.gap(px(16.))
		.when(!hang, |el| el.top(rise * (1. - reveal)).opacity(shown))
		.child(pixel::stepped_popup_backdrop(look_fill, rim, corners))
		.child(title)
		.child(inner_body)
		.on_prepaint(move |bounds, window, _| {
			let h = Some(bounds.size.height);
			if full_h.replace(h) != h && hang_reveal < 0.999 {
				crate::motion::redraw_next_frame(window);
			}
		});
	let card_el = if hang {
		card_box.into_any_element()
	} else {
		card_box.id(reg(&format!("dialog:{}", card.name))).test_support().into_any_element()
	};
	let popup_el = wrap_dialog_popup(card.name, card_el, (hang, card.width), (hang_reveal, hang_opacity, measured));
	let dim_surface = div().absolute().top(bar_h).left_0().right_0().bottom_0().bg(dim_base.opacity(dimmed));
	if open.closing() {
		return closing_host(room, hang, bar_h, dim_surface, popup_el);
	}
	let on_dim = close.clone();
	let strip_h = title_strip::covered_height(bar_h, window);
	let dim = div()
		.size_full()
		.relative()
		.child(dim_surface.occlude().on_mouse_down(MouseButton::Left, move |_, window, cx| {
			cx.stop_propagation();
			if closable {
				on_dim(window, cx);
			}
		}))
		.when(strip_h > px(0.), |el| el.child(title_strip::strip(strip_h, true)));
	Dialog::new(cx)
		.focus_handle(open.keys.clone())
		.accessibility_label(label)
		.close_on_escape(closable)
		.dismiss_below_y(strip_h)
		.on_ok(|_, _, _| false)
		.when(hang, |d| d.items_start().justify_center().pt(bar_h))
		.backdrop(dim)
		.popup(popup_el)
		.on_open_change(move |opened, _, window, cx| {
			if !opened && closable {
				close(window, cx);
			}
		})
		.into_any_element()
}
