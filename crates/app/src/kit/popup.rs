//! Anchored pop-ups: the shared host for menus and pop-up cards. Open, it hangs from its trigger
//! over the page (and over dialogs), takes the keys, closes on Esc or on a press outside and gives
//! the keys back where they were. A floating pop-up sits 4 pt off its trigger, has a rim and
//! translates 4 pt on enter (160 ms) and exit (110 ms). A pop-up opened from a key in a bar hangs
//! from it, as Tauri's `.lh-hang`: it starts at the bar's lower edge with one side lined up with
//! its key, has no rim, is square where it meets the bar, grows down out of it (220 ms) with the
//! bar stepping out into it on both sides, and its menu rows arrive after it, top first.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::base::{ElementExt as _, Popup, Selectable};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Bounds, Context, ElementId, Entity, FocusHandle, Global, Hsla, KeyDownEvent, MouseButton, Pixels, Role, SharedString, TestSupportExt as _, WeakEntity, Window, WindowId, div, px};

use super::pixel::{self, NOOK_SIZE, NookKind, SHEET_STEP};
use super::reg;
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::Travel;
use crate::motion::moment::Moment;

const TRIGGER_CONTEXT: &str = "Popover";
const CONTENT_CONTEXT: &str = "PopoverContent";
const OFFSET: Pixels = px(4.);

/// What a pop-up opens from. Open, a key drops its tooltip, so the tip never covers its own pop-up
/// (a native `title` stays hidden after the press the same way).
pub(crate) trait Trigger: Selectable + IntoElement + 'static {
	fn opened(self) -> Self {
		self
	}
}

/// Where a bar was last drawn, down the window: its top and its lower edge.
type BarSpan = Rc<Cell<Option<(Pixels, Pixels)>>>;

/// Each bar a pop-up can hang from, per window. The span itself is the bar's element state, so it
/// goes when the bar stops being drawn or its window closes, and a gone bar is never read.
#[derive(Default)]
struct Bars(HashMap<(WindowId, &'static str), Weak<Cell<Option<(Pixels, Pixels)>>>>);

impl Global for Bars {}

/// The span of the bar `name` (the top bar, a line of it, the menu row), for the pop-ups that hang
/// from a key in it. Call it while drawing the bar and set it from the bar's prepaint.
pub(crate) fn bar_span(name: &'static str, window: &mut Window, cx: &mut App) -> BarSpan {
	let span = window.use_keyed_state(ElementId::Name(format!("bar-span:{name}").into()), cx, |_, _| Rc::new(Cell::new(None))).read(cx).clone();
	let id = window.window_handle().window_id();
	let bars = &mut cx.default_global::<Bars>().0;
	bars.retain(|_, span| span.strong_count() > 0);
	bars.insert((id, name), Rc::downgrade(&span));
	span
}

/// The lower edge of the bar that holds a key drawn at `key`, when one does.
fn bar_edge(key: Bounds<Pixels>, window: &Window, cx: &App) -> Option<Pixels> {
	let id = window.window_handle().window_id();
	let middle = key.center().y;
	cx.try_global::<Bars>()?.0.iter().filter(|((window_id, _), _)| *window_id == id).find_map(|(_, span)| {
		let (top, bottom) = span.upgrade()?.get()?;
		(top <= middle && middle <= bottom).then_some(bottom)
	})
}

/// Live open/leave phase handed to a pop-up body so hanging menus and peek sheets can animate
/// their own clip reveal and staggered rows.
#[derive(Clone, Copy)]
pub(crate) struct PopupPhase {
	pub(crate) open: bool,
	pub(crate) opened: Option<Moment>,
	pub(crate) closing: Option<Moment>,
}

impl PopupPhase {
	/// Evaluates a staggered child entrance (`50ms + 28ms * index.min(4)`, `160ms` ease-out) or
	/// fade-out on close (`110ms` ease-in). Returns `(opacity, travel_0_to_1)`.
	pub(crate) fn row_motion(&self, index: usize, window: &mut Window, cx: &App) -> (f32, f32) {
		let pop = cx.look().moves.pop;
		if !self.open {
			let left = self.closing.map_or(1., |m| m.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx));
			return (1. - left, 1.);
		}
		let Some(opened) = self.opened else { return (1., 1.) };
		let delay = Duration::from_millis(50 + 28 * (index.min(4) as u64));
		let opacity = opened.at(pop.enter, delay, Travel::Tone, window, cx);
		let slide = opened.at(pop.enter, delay, Travel::Place, window, cx);
		(opacity, slide)
	}
}

/// An anchored pop-up's state, kept between frames by its id.
pub(crate) struct PopupState {
	open: bool,
	opened: Option<Moment>,
	closing: Option<Moment>,
	focus: FocusHandle,
	back_to: Option<FocusHandle>,
	on_open: Option<OnAction>,
}

impl PopupState {
	fn new(cx: &mut App) -> PopupState {
		PopupState { open: false, opened: None, closing: None, focus: cx.focus_handle(), back_to: None, on_open: None }
	}

	pub(crate) fn is_open(&self) -> bool {
		self.open
	}

	fn is_shown(&self) -> bool {
		self.open || self.closing.is_some()
	}

	pub(crate) fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.open {
			return;
		}
		if let Some(hook) = self.on_open.clone() {
			hook(window, cx);
		}
		self.back_to = window.focused(cx);
		self.open = true;
		self.opened = Some(Moment::now(cx));
		self.closing = None;
		window.focus(&self.focus, cx);
		cx.notify();
	}

	pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if !self.open {
			return;
		}
		self.open = false;
		self.closing = Some(Moment::now(cx));
		let restore = self.back_to.take();
		if self.focus.contains_focused(window, cx) {
			match restore {
				Some(back) => window.focus(&back, cx),
				None => window.blur(cx),
			}
		}
		cx.notify();
	}

	fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.open {
			self.close(window, cx);
		} else {
			self.open(window, cx);
		}
	}

	fn focus_handle(&self) -> FocusHandle {
		self.focus.clone()
	}
}

/// Handle passed to a pop-up's body so any key inside it can close it.
#[derive(Clone)]
pub(crate) struct PopupControl {
	state: Entity<PopupState>,
	parent: gpui_kit::EntityId,
}

impl PopupControl {
	pub(crate) fn close(&self, window: &mut Window, cx: &mut App) {
		self.state.update(cx, |state, cx| state.close(window, cx));
		cx.notify(self.parent);
	}
}

#[derive(Default)]
struct PopupRegistry(HashMap<SharedString, (WeakEntity<PopupState>, gpui_kit::EntityId)>);

impl Global for PopupRegistry {}

fn register(id: &SharedString, state: &Entity<PopupState>, parent: gpui_kit::EntityId, cx: &mut App) {
	if !cx.has_global::<PopupRegistry>() {
		cx.set_global(PopupRegistry::default());
	}
	let registry = cx.global_mut::<PopupRegistry>();
	registry.0.retain(|_, (weak, _)| weak.upgrade().is_some());
	registry.0.insert(id.clone(), (state.downgrade(), parent));
}

fn registered(id: &str, cx: &App) -> Option<(Entity<PopupState>, gpui_kit::EntityId)> {
	let (weak, parent) = cx.try_global::<PopupRegistry>()?.0.get(id)?;
	Some((weak.upgrade()?, *parent))
}

fn state_key(id: &str) -> ElementId {
	ElementId::Name(format!("popup-state:{id}").into())
}

fn state_of(id: &str, window: &mut Window, cx: &mut App) -> Entity<PopupState> {
	window.use_keyed_state(state_key(id), cx, |_, cx| PopupState::new(cx))
}

/// Whether the pop-up `id` is open or playing its leave. Safe to call outside render.
pub(crate) fn is_shown(id: &str, cx: &App) -> bool {
	registered(id, cx).is_some_and(|(state, _)| state.read(cx).is_shown())
}

/// Opens the pop-up `id` from outside its trigger. Safe to call from event handlers outside render.
pub(crate) fn open(id: &str, window: &mut Window, cx: &mut App) -> bool {
	let Some((state, parent)) = registered(id, cx) else { return false };
	state.update(cx, |state, cx| state.open(window, cx));
	cx.notify(parent);
	true
}

/// Closes the pop-up `id` from outside its trigger, returning focus where it was.
pub(crate) fn close(id: &str, window: &mut Window, cx: &mut App) -> bool {
	let Some((state, parent)) = registered(id, cx) else { return false };
	state.update(cx, |state, cx| state.close(window, cx));
	cx.notify(parent);
	true
}

fn travel_offset(anchor: Anchor, travel: Pixels, near: f32) -> Pixels {
	let rest = travel * (1. - near);
	match anchor {
		Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => -rest,
		_ => rest,
	}
}

pub(crate) type OnAction = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type OnKey = Rc<dyn Fn(&KeyDownEvent, &PopupControl, &mut Window, &mut App)>;

pub(crate) struct HostSpec {
	pub(crate) id: SharedString,
	pub(crate) anchor: Anchor,
	/// Hangs from the lower edge of the bar its trigger is in; the body draws it with `surface`.
	pub(crate) hang: bool,
	pub(crate) on_open: Option<OnAction>,
	pub(crate) on_key: Option<OnKey>,
}

/// What a pop-up saw last frame: its key, and its own size once it was drawn.
#[derive(Default, Clone, Copy)]
struct Seen {
	key: Option<Bounds<Pixels>>,
	size: Option<gpui_kit::Size<Pixels>>,
}

/// The Kit's pop-up around `trigger`, and the anchor it was placed by. A hanging one is held down to
/// the lower edge of the bar holding its key. Any other floats `OFFSET` off its key on `anchor`'s
/// side, or on the other side when only that one has room for it, so it never covers its key.
fn placed<T: Trigger>(id: &str, anchor: Anchor, hang: bool, trigger: T, window: &mut Window, cx: &mut App) -> (Popup, Anchor) {
	// The key as last drawn: the key itself while closed, so the first open frame is close, then the
	// box the Kit anchors to, which can round half a point apart from it.
	let seen = window.use_keyed_state(ElementId::Name(format!("popup-seen:{id}").into()), cx, |_, _| Rc::new(Cell::new(Seen::default()))).read(cx).clone();
	let (anchor, offset) = if hang {
		let to_bar = seen.get().key.and_then(|key| bar_edge(key, window, cx).map(|edge| (edge - key.bottom()).max(px(0.))));
		(anchor, to_bar.unwrap_or(px(0.)))
	} else {
		(fitted(anchor, seen.get(), window.viewport_size().height), OFFSET)
	};
	// The layout check finds a pop-up's key by this region.
	let key = div().id(reg(&format!("pop-key:{id}"))).when(hang, |key| key.flex().flex_none()).child(trigger).on_prepaint({
		let seen = seen.clone();
		move |key, _, _| seen.set(Seen { key: Some(key), ..seen.get() })
	});
	let popup = Popup::new(SharedString::from(format!("popup:{id}")), key.test_support().into_any_element())
		.anchor(anchor)
		.offset(offset)
		.on_position(move |at, key| seen.set(Seen { key: Some(key), size: Some(at.bounds.size) }));
	(popup, anchor)
}

/// `anchor`, or its mirror above or below the key when the pop-up of the size last drawn has no
/// room on `anchor`'s side and the other side has more.
fn fitted(anchor: Anchor, seen: Seen, window_h: Pixels) -> Anchor {
	let (Some(key), Some(size)) = (seen.key, seen.size) else { return anchor };
	let below = window_h - px(POPUP_EDGE) - key.bottom() - OFFSET;
	let above = key.top() - px(POPUP_EDGE) - OFFSET;
	let (mirror, here, there) = match anchor {
		Anchor::TopLeft => (Anchor::BottomLeft, below, above),
		Anchor::TopCenter => (Anchor::BottomCenter, below, above),
		Anchor::TopRight => (Anchor::BottomRight, below, above),
		Anchor::BottomLeft => (Anchor::TopLeft, above, below),
		Anchor::BottomCenter => (Anchor::TopCenter, above, below),
		Anchor::BottomRight => (Anchor::TopRight, above, below),
		Anchor::LeftCenter | Anchor::RightCenter => return anchor,
	};
	if size.height > here && there > here { mirror } else { anchor }
}

/// Where the Kit keeps a pop-up from the window's edge.
const POPUP_EDGE: f32 = 8.;

/// Anchors a pop-up surface to `trigger`, owning open/leave motion, focus capture and return, Esc
/// and outside press. `body` receives `(control, phase, window, cx)`.
pub(crate) fn host<T>(
	spec: HostSpec,
	trigger: T,
	body: impl FnOnce(PopupControl, PopupPhase, &mut Window, &mut App) -> AnyElement,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement
where
	T: Trigger,
{
	let state = state_of(&spec.id, window, cx);
	let parent = window.current_view();
	register(&spec.id, &state, parent, cx);
	let pop = cx.look().moves.pop;
	let gone = state.read(cx).closing.is_some_and(|closing| closing.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx) >= 1.);
	state.update(cx, |state, _| {
		state.on_open = spec.on_open;
		if gone {
			state.closing = None;
		}
	});
	let (is_open, opened, closing, focus) = {
		let state = state.read(cx);
		(state.open, state.opened, state.closing, state.focus_handle())
	};
	let selected = trigger.is_selected() || is_open;
	let trigger = trigger.selected(selected);
	let trigger = if is_open { trigger.opened() } else { trigger };
	let (popup, anchor) = placed(&spec.id, spec.anchor, spec.hang, trigger, window, cx);
	let popup = popup
		.key_context(TRIGGER_CONTEXT)
		.on_action({
			let state = state.clone();
			move |_: &Confirm, window, cx| {
				state.update(cx, |state, cx| state.toggle(window, cx));
				cx.notify(parent);
			}
		})
		.on_mouse_down(MouseButton::Left, {
			let state = state.clone();
			move |_, window, cx| {
				cx.stop_propagation();
				if state.read(cx).is_open() == is_open {
					state.update(cx, |state, cx| state.toggle(window, cx));
					cx.notify(parent);
				}
			}
		});
	if !is_open && closing.is_none() {
		return popup.into_any_element();
	}
	let phase = PopupPhase { open: is_open, opened, closing };
	let (opacity, offset_y) = if spec.hang {
		(1., px(0.))
	} else {
		match (is_open, opened, closing) {
			(true, Some(opened), _) => (
				opened.at(pop.enter, Duration::ZERO, Travel::Tone, window, cx),
				travel_offset(anchor, pop.travel, opened.at(pop.enter, Duration::ZERO, Travel::Place, window, cx)),
			),
			(false, _, Some(closing)) => (
				1. - closing.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx),
				travel_offset(anchor, pop.travel, 1. - closing.at(pop.leave, Duration::ZERO, Travel::Place, window, cx)),
			),
			_ => (1., px(0.)),
		}
	};
	let control = PopupControl { state: state.clone(), parent };
	let surface = body(control.clone(), phase, window, cx);
	let wrapped = div().relative().top(offset_y).opacity(opacity).child(surface);
	if !is_open {
		return popup.content(wrapped).into_any_element();
	}
	let on_key = spec.on_key;
	let content = div()
		.id(ElementId::Name(format!("reg:popup:{}", spec.id).into()))
		.role(Role::Dialog)
		.occlude()
		.tab_group()
		.track_focus(&focus)
		.key_context(CONTENT_CONTEXT)
		.when_some(on_key, move |this, on_key| {
			this.capture_key_down(move |event: &KeyDownEvent, window, cx| on_key(event, &control, window, cx))
		})
		.on_action({
			let state = state.clone();
			move |_: &Cancel, window, cx| {
				cx.stop_propagation();
				state.update(cx, |state, cx| state.close(window, cx));
				cx.notify(parent);
			}
		})
		.on_mouse_down_out({
			let state = state.clone();
			move |_, window, cx| {
				window.prevent_default();
				state.update(cx, |state, cx| state.close(window, cx));
				cx.notify(parent);
			}
		})
		.child(wrapped)
		.test_support();
	popup.content(content).into_any_element()
}

/// How a pop-up's surface is drawn: its fill, the rim it has while floating, and its size.
pub(crate) struct Surface {
	pub(crate) fill: Hsla,
	pub(crate) rim: Hsla,
	pub(crate) size: Size,
}

/// A pop-up's width and its padding across and down.
#[derive(Clone, Copy)]
pub(crate) struct Size {
	pub(crate) width: Pixels,
	pub(crate) across: Pixels,
	pub(crate) down: Pixels,
}

impl Size {
	/// The same padding on every side.
	pub(crate) fn even(width: Pixels, padding: Pixels) -> Size {
		Size { width, across: padding, down: padding }
	}
}

/// `body` on a pop-up's surface, the region `reg:<name>`. Floating, it has four stepped corners
/// and its rim. Hanging (`phase` given), it has no rim, is square on top, grows down to its full
/// height and the bar steps out into it on both sides, as `.lh-hang` and `.lh-hang-body` do.
pub(crate) fn surface(name: &str, look: Surface, hang: Option<PopupPhase>, body: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let reg_id = reg(name);
	let max_w = (window.viewport_size().width - px(16.)).max(px(140.));
	let width = look.size.width.min(max_w);
	let corners = if hang.is_some() { [0., 0., SHEET_STEP, SHEET_STEP] } else { [SHEET_STEP; 4] };
	let rim = (hang.is_none() && look.rim != look.fill).then_some(look.rim);
	let box_ = div().relative().w(width).px(look.size.across).py(look.size.down).child(pixel::stepped_popup_backdrop(look.fill, rim, corners)).child(body);
	let Some(phase) = hang else {
		return box_.id(reg_id).test_support().into_any_element();
	};
	let full_h = window.use_keyed_state(ElementId::Name(format!("popup-h:{name}").into()), cx, |_, _| Rc::new(Cell::new(None::<Pixels>))).read(cx).clone();
	let (reveal, nook_share) = hang_progress(phase, window, cx);
	let measure = full_h.clone();
	let box_ = box_.on_prepaint(move |bounds, _, _| measure.set(Some(bounds.size.height)));
	// Unmeasured, it shows nothing for its first frame rather than its full height.
	let clipped = if reveal < 0.999 { div().id(reg_id).w(width).h(full_h.get().unwrap_or(px(0.)) * reveal).overflow_hidden().child(box_) } else { div().id(reg_id).w(width).child(box_) };
	let nook_h = px(NOOK_SIZE * nook_share);
	let shown = nook_share > 0.01;
	let left = shown.then(|| div().absolute().top_0().left(px(-NOOK_SIZE)).h(nook_h).overflow_hidden().child(pixel::nook(NookKind::TopRight, look.fill)));
	let right = shown.then(|| div().absolute().top_0().right(px(-NOOK_SIZE)).h(nook_h).overflow_hidden().child(pixel::nook(NookKind::TopLeft, look.fill)));
	div().relative().children(left).children(right).child(clipped.test_support()).into_any_element()
}

/// How far a hanging surface has grown down and its nooks in, each 0 to 1.
fn hang_progress(phase: PopupPhase, window: &mut Window, cx: &App) -> (f32, f32) {
	let (enter, leave, nook_in): (Move, Move, Move) = {
		let moves = &cx.look().moves;
		(moves.dialog.enter, moves.pop.leave, moves.hover.enter)
	};
	if !phase.open {
		let left = phase.closing.map_or(1., |m| m.at(leave, Duration::ZERO, Travel::Place, window, cx));
		let nook = phase.closing.map_or(1., |m| m.at(leave, Duration::ZERO, Travel::Tone, window, cx));
		return (1. - left, 1. - nook);
	}
	let Some(opened) = phase.opened else { return (1., 1.) };
	(opened.at(enter, Duration::ZERO, Travel::Place, window, cx), opened.at(nook_in, Duration::ZERO, Travel::Place, window, cx))
}

/// A pop-up card floating off `trigger`, in the look's `card` size.
pub(crate) fn card<T: Trigger>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, body: impl FnOnce(PopupControl, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let size = {
		let card = &cx.look().tokens.card;
		Size::even(card.width, card.padding)
	};
	card_with(HostSpec { id: id.into(), anchor, hang: false, on_open: None, on_key: None }, trigger, size, body, window, cx)
}

/// A pop-up card of its own `size` hanging from a key in a bar.
pub(crate) fn hanging_card<T: Trigger>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, size: Size, body: impl FnOnce(PopupControl, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	card_with(HostSpec { id: id.into(), anchor, hang: true, on_open: None, on_key: None }, trigger, size, body, window, cx)
}

fn card_with<T: Trigger>(spec: HostSpec, trigger: T, size: Size, body: impl FnOnce(PopupControl, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let (name, hang) = (format!("card:{}", spec.id), spec.hang);
	host(
		spec,
		trigger,
		move |control, phase, window, cx| {
			let look = &cx.look().tokens.card;
			let look = Surface { fill: look.fill, rim: look.rim, size };
			let body = body(control, window, cx);
			surface(&name, look, hang.then_some(phase), body, window, cx)
		},
		window,
		cx,
	)
}
