//! Anchored pop-ups: the shared host for menus and pop-up cards. Open, it hangs from its trigger
//! over the page (and over dialogs), takes the keys, closes on Esc or on a press outside and gives
//! the keys back where they were. A floating pop-up sits 4 pt off its trigger, has a rim and
//! translates 4 pt on enter (240 ms) and exit (200 ms). A pop-up opened from a key in a bar hangs
//! from it, as Tauri's `.lh-hang`: it starts at the bar's lower edge with one side lined up with
//! its key and has no rim. A menu or card hanging there fades in and out in place; a sheet grows
//! down out of the bar and fades out from the height it had reached. One that is sent off part of
//! the way in leaves from where it is drawn, and one opened again while it leaves comes back from
//! where it is drawn.

mod place;
mod surface;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::base::Selectable;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Context, ElementId, Entity, FocusHandle, Global, KeyDownEvent, MouseButton, Pixels, Point, Role, SharedString, TestSupportExt as _, WeakEntity, Window, div, px};

use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::Travel;
use crate::motion::moment::Moment;
use place::{Placed, placed};
pub(crate) use place::{Bar, bar_edge, bar_span};
#[cfg(all(test, target_os = "macos"))]
pub(crate) use place::POPUP_EDGE;
pub(crate) use surface::{Size, Surface, sheet_surface, surface};

const TRIGGER_CONTEXT: &str = "Popover";
const CONTENT_CONTEXT: &str = "PopoverContent";

/// What a pop-up opens from. Open, a key drops its tooltip, so the tip never covers its own pop-up
/// (a native `title` stays hidden after the press the same way).
pub(crate) trait Trigger: Selectable + IntoElement + 'static {
	fn opened(self) -> Self {
		self
	}
}

/// Live open/leave phase handed to a pop-up body so a surface can draw how far in it has come.
#[derive(Clone, Copy)]
pub(crate) struct PopupPhase {
	pub(crate) open: bool,
	pub(crate) opened: Option<Moment>,
	pub(crate) closing: Option<Moment>,
	/// How it was leaving when it was opened again, so its way in goes on from what was drawn.
	pub(crate) resumed: Option<Resumed>,
	/// Monotonic count of opens so lazy pop-up bodies reset per-open state without an eager `on_open` hook.
	pub(crate) open_gen: u64,
	/// The most height a floating pop-up may take on its side of its key, once the Kit has measured
	/// it: down to the window's edge, or up to the lowest bar above the key. `surface` holds the
	/// body inside it.
	pub(crate) room: Option<Pixels>,
}

/// A pop-up opened again while it was still leaving: how far in it had come before it was sent
/// off, when it was sent off and when it was opened again.
#[derive(Clone, Copy)]
pub(crate) struct Resumed {
	opened: Option<Moment>,
	closing: Moment,
	at: Moment,
}

impl Resumed {
	/// How far in it had come when it was sent off, on the way in `enter`.
	pub(crate) fn reached(self, enter: Move, travel: Travel, cx: &App) -> f32 {
		self.opened.map_or(1., |opened| opened.share_at(self.closing, (enter, Duration::ZERO), travel, cx))
	}

	/// How far along its leave `leave` it was when it was opened again.
	pub(crate) fn left(self, leave: Move, cx: &App) -> f32 {
		self.closing.share_at(self.at, (leave, Duration::ZERO), Travel::Tone, cx)
	}

	/// What was drawn of it when it was opened again.
	pub(crate) fn drawn(self, (enter, leave): (Move, Move), travel: Travel, cx: &App) -> f32 {
		self.reached(enter, travel, cx) * (1. - self.left(leave, cx))
	}
}

/// A share that goes on from `from` to whole as `share` goes from 0 to 1.
pub(crate) fn blend(from: f32, share: f32) -> f32 {
	from + (1. - from) * share
}

/// How far the pointer must move off the key for the release over a row to pick it, so a click
/// the menu has come under is never a pick.
const DRAG_OFF: f32 = 4.;

/// The least a floating pop-up's body shrinks to, whatever the room: its head and two rows.
fn least(cx: &App) -> Pixels {
	cx.look().tokens.menu.row * 3.
}

/// An anchored pop-up's state, kept between frames by its id.
pub(crate) struct PopupState {
	open: bool,
	opened: Option<Moment>,
	closing: Option<Moment>,
	resumed: Option<Resumed>,
	open_gen: u64,
	/// Whether the key was pressed while the pop-up showed open, so its release closes rather than
	/// opens: the press outside the pop-up has already closed it.
	pressed_open: bool,
	/// Where a menu's key opened it on a press that is still held: a release over one of its rows,
	/// after the pointer has been dragged off the key, picks that row, and one anywhere else leaves
	/// it open.
	dragging: Option<Point<Pixels>>,
	focus: FocusHandle,
	back_to: Option<FocusHandle>,
	on_open: Option<OnAction>,
	on_cancel: Option<OnCancel>,
}

impl PopupState {
	fn new(cx: &mut App) -> PopupState {
		PopupState { open: false, opened: None, closing: None, resumed: None, open_gen: 0, pressed_open: false, dragging: None, focus: cx.focus_handle(), back_to: None, on_open: None, on_cancel: None }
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
		self.back_to = window.focused(cx);
		self.open = true;
		self.open_gen = self.open_gen.wrapping_add(1);
		let now = Moment::now(cx);
		self.resumed = self.closing.map(|closing| Resumed { opened: self.opened, closing, at: now });
		self.opened = Some(now);
		self.closing = None;
		window.focus(&self.focus, cx);
		if let Some(hook) = self.on_open.clone() {
			hook(window, cx);
		}
		cx.notify();
	}

	pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if !self.open {
			return;
		}
		self.open = false;
		self.closing = Some(Moment::now(cx));
		// The body gives its step again when it next opens; held past this, the step would keep
		// this state alive through the control it holds.
		self.on_cancel = None;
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

	/// Whether the press that opened the menu is let go on a row at `at` now, a drag from the key
	/// and not the click's own release: true once, so the row picks.
	pub(crate) fn released_on_row(&self, at: Point<Pixels>, cx: &mut App) -> bool {
		self.state.update(cx, |state, _| {
			let from = state.dragging.take();
			state.open && from.is_some_and(|from| f32::from(at.x - from.x).hypot(f32::from(at.y - from.y)) > DRAG_OFF)
		})
	}

	/// A press of its own on a row: the row picks on its release as any row does.
	pub(crate) fn pressed_on_row(&self, cx: &mut App) {
		self.state.update(cx, |state, _| state.dragging = None);
	}

	/// Gives Esc a step to take before it closes the pop-up, such as going back a level.
	pub(crate) fn on_cancel(&self, step: OnCancel, cx: &mut App) {
		self.state.update(cx, |state, _| state.on_cancel = Some(step));
	}
}

#[derive(Default)]
struct PopupRegistry(HashMap<SharedString, (WeakEntity<PopupState>, gpui_kit::EntityId)>);

impl Global for PopupRegistry {}

/// Prune dead weak popup handles lazily once the registry reaches this size.
const REGISTRY_PRUNE_AT: usize = 64;

fn register(id: &SharedString, state: &Entity<PopupState>, parent: gpui_kit::EntityId, cx: &mut App) {
	if !cx.has_global::<PopupRegistry>() {
		cx.set_global(PopupRegistry::default());
	}
	let registry = cx.global_mut::<PopupRegistry>();
	if let Some(entry) = registry.0.get_mut(id.as_ref()) {
		if entry.0.entity_id() != state.entity_id() || entry.1 != parent {
			*entry = (state.downgrade(), parent);
		}
		return;
	}
	if registry.0.len() >= REGISTRY_PRUNE_AT {
		registry.0.retain(|_, (weak, _)| weak.upgrade().is_some());
	}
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

/// Whether the pop-up `id` is open, not leaving. Safe to call outside render.
pub(crate) fn is_open(id: &str, cx: &App) -> bool {
	registered(id, cx).is_some_and(|(state, _)| state.read(cx).open)
}

/// How far the page behind the pop-up `id` has receded, from 0 to 1: it follows the pop-up's
/// growing open and its leave, so a sheet and the page behind it move together.
pub(crate) fn recede_share(id: &str, window: &mut Window, cx: &App) -> f32 {
	let Some((state, _)) = registered(id, cx) else { return 0. };
	let phase = {
		let state = state.read(cx);
		PopupPhase { open: state.open, opened: state.opened, closing: state.closing, resumed: state.resumed, open_gen: state.open_gen, room: None }
	};
	let enter = cx.look().moves.dialog.enter;
	surface::hang_share(phase, enter, window, cx)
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
/// Esc's own step in an open pop-up: true when it took one, so Esc does not close it.
pub(crate) type OnCancel = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

pub(crate) struct HostSpec {
	pub(crate) id: SharedString,
	pub(crate) anchor: Anchor,
	/// Hangs from the lower edge of the bar its trigger is in; the body draws it with `surface`.
	pub(crate) hang: bool,
	/// Opens and closes as the press is let go on the key, so a press dragged off it does nothing;
	/// else on the press, as a menu's key does.
	pub(crate) on_release: bool,
	pub(crate) on_open: Option<OnAction>,
	pub(crate) on_key: Option<OnKey>,
	/// The most height a body whose list changes while open can take. A floating pop-up picks its
	/// side for it, so a longer list never lands on a side with no room for it; with none, for its
	/// first drawn size in this opening.
	pub(crate) tallest: Option<Pixels>,
}

fn popup_motion(hang: bool, anchor: Anchor, phase: PopupPhase, window: &mut Window, cx: &App) -> (f32, Pixels) {
	if hang {
		return (1., px(0.));
	}
	let pop = cx.look().moves.pop;
	match (phase.open, phase.opened, phase.closing) {
		(true, Some(opened), _) => {
			// Opened again while it left, it comes back from what was drawn.
			let from = |travel| phase.resumed.map_or(0., |resumed| resumed.drawn((pop.enter, pop.leave), travel, cx));
			(
				blend(from(Travel::Tone), opened.at(pop.enter, Duration::ZERO, Travel::Tone, window, cx)),
				travel_offset(anchor, pop.travel, blend(from(Travel::Place), opened.at(pop.enter, Duration::ZERO, Travel::Place, window, cx))),
			)
		}
		(false, opened, Some(closing)) => {
			// It leaves from how far in it had come, so one sent off early does not jump to whole first.
			let reached = |travel| opened.map_or(1., |opened| opened.share_at(closing, (pop.enter, Duration::ZERO), travel, cx));
			(
				reached(Travel::Tone) * (1. - closing.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx)),
				travel_offset(anchor, pop.travel, reached(Travel::Place) * (1. - closing.at(pop.leave, Duration::ZERO, Travel::Place, window, cx))),
			)
		}
		_ => (1., px(0.)),
	}
}

/// `popup` with its key's presses wired: a menu's key toggles on the press; a sheet's opens on the
/// release, and closes on it when the press found it open (the press outside has already closed it).
fn wire_trigger(popup: gpui_kit::base::Popup, state: &Entity<PopupState>, (on_release, is_open, parent): (bool, bool, gpui_kit::EntityId)) -> gpui_kit::base::Popup {
	let popup = popup.key_context(TRIGGER_CONTEXT).on_action({
		let state = state.clone();
		move |_: &Confirm, window, cx| {
			state.update(cx, |state, cx| state.toggle(window, cx));
			cx.notify(parent);
		}
	});
	if on_release {
		popup
			.on_mouse_down(MouseButton::Left, {
				let state = state.clone();
				move |_, _, cx| {
					// The bar behind the key would take the press for a window drag.
					cx.stop_propagation();
					state.update(cx, |state, _| state.pressed_open = is_open);
				}
			})
			.on_click({
				let state = state.clone();
				move |_, window, cx| {
					state.update(cx, |state, cx| if state.pressed_open { state.close(window, cx) } else { state.open(window, cx) });
					cx.notify(parent);
				}
			})
	} else {
		popup.on_mouse_down(MouseButton::Left, {
			let state = state.clone();
			move |event, window, cx| {
				cx.stop_propagation();
				// A press outside the pop-up closes it first, so the key's own press then only closes.
				if state.read(cx).is_open() == is_open {
					state.update(cx, |state, cx| {
						state.toggle(window, cx);
						state.dragging = state.open.then_some(event.position);
					});
					cx.notify(parent);
				}
			}
		})
	}
}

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
	if gone || spec.on_open.is_some() || state.read(cx).on_open.is_some() {
		state.update(cx, |state, _| {
			state.on_open = spec.on_open.clone();
			if gone {
				state.closing = None;
			}
		});
	}
	let (is_open, opened, closing, resumed, open_gen, focus) = {
		let state = state.read(cx);
		(state.open, state.opened, state.closing, state.resumed, state.open_gen, state.focus_handle())
	};
	let selected = trigger.is_selected() || is_open;
	let trigger = trigger.selected(selected);
	let trigger = if is_open { trigger.opened() } else { trigger };
	let Placed { popup, anchor, sized, room } = placed(&spec, open_gen, trigger, window, cx);
	let popup = wire_trigger(popup, &state, (spec.on_release, is_open, parent));
	if !is_open && closing.is_none() {
		return popup.into_any_element();
	}
	let phase = PopupPhase { open: is_open, opened, closing, resumed, open_gen, room };
	let (opacity, offset_y) = popup_motion(spec.hang, anchor, phase, window, cx);
	// A floating pop-up with no `tallest` is drawn unseen until the Kit has measured it in this
	// opening: until then its side is not picked and its height not held to its room, so it may lie
	// over its key for that one frame.
	let opacity = if spec.hang || sized {
		opacity
	} else {
		window.request_animation_frame();
		0.
	};
	let control = PopupControl { state: state.clone(), parent };
	let surface = body(control.clone(), phase, window, cx);
	let wrapped = div().relative().top(offset_y).opacity(opacity).child(surface);
	if !is_open {
		return popup.content(crate::motion::inert(wrapped)).into_any_element();
	}
	let on_key = spec.on_key;
	// The layout check tells a hanging pop-up (`reg:hang:`) from a floating one (`reg:popup:`).
	let kind = if spec.hang { "hang" } else { "popup" };
	let content = div()
		.id(ElementId::Name(format!("reg:{kind}:{}", spec.id).into()))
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
				let step = state.read(cx).on_cancel.clone();
				if !step.is_some_and(|step| step(window, cx)) {
					state.update(cx, |state, cx| state.close(window, cx));
				}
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

/// A pop-up card floating off `trigger`, in the look's `card` size.
pub(crate) fn card<T: Trigger>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, body: impl FnOnce(PopupControl, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let size = {
		let card = &cx.look().tokens.card;
		Size::even(card.width, card.padding)
	};
	card_with(HostSpec { id: id.into(), anchor, hang: false, on_release: false, on_open: None, on_key: None, tallest: None }, trigger, size, body, window, cx)
}

/// A pop-up card of its own `size` hanging from a key in a bar.
pub(crate) fn hanging_card<T: Trigger>(id: impl Into<SharedString>, trigger: T, anchor: Anchor, size: Size, body: impl FnOnce(PopupControl, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	card_with(HostSpec { id: id.into(), anchor, hang: true, on_release: false, on_open: None, on_key: None, tallest: None }, trigger, size, body, window, cx)
}

fn card_with<T: Trigger>(spec: HostSpec, trigger: T, size: Size, body: impl FnOnce(PopupControl, &mut Window, &mut App) -> AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
	let (name, hang) = (format!("card:{}", spec.id), spec.hang);
	host(
		spec,
		trigger,
		move |control, phase, window, cx| {
			let look = &cx.look().tokens.card;
			let look = Surface { fill: look.fill, size, most: None };
			let body = body(control, window, cx);
			surface(&name, look, phase, hang, body, window, cx)
		},
		window,
		cx,
	)
}
