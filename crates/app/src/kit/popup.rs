//! Anchored pop-ups: the shared host for menus and pop-up cards. Open, it hangs from its trigger
//! over the page (and over dialogs), takes the keys, closes on Esc or on a press outside and gives
//! the keys back where they were. Floating pop-ups translate 4 pt on both enter (160 ms) and exit
//! (110 ms); top-bar hanging menus sit flush (`0 pt` offset) and play a 220 ms top-down reveal
//! with staggered child rows.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::base::{Popup, Selectable};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Context, ElementId, Entity, FocusHandle, Global, KeyDownEvent, MouseButton, Pixels, Role, SharedString, TestSupportExt as _, WeakEntity, Window, div, px};

use super::pixel::{self, SHEET_STEP};
use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

const TRIGGER_CONTEXT: &str = "Popover";
const CONTENT_CONTEXT: &str = "PopoverContent";
const OFFSET: Pixels = px(4.);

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
	/// Flush top-bar hanging mode: 0 pt offset, body owns its 220 ms clip reveal and nooks.
	pub(crate) hang: bool,
	pub(crate) on_open: Option<OnAction>,
	pub(crate) on_key: Option<OnKey>,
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
	T: Selectable + IntoElement + 'static,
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
	let popup = Popup::new(SharedString::from(format!("popup:{}", spec.id)), trigger)
		.anchor(spec.anchor)
		.offset(if spec.hang { px(2.) } else { OFFSET })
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
				travel_offset(spec.anchor, pop.travel, opened.at(pop.enter, Duration::ZERO, Travel::Place, window, cx)),
			),
			(false, _, Some(closing)) => (
				1. - closing.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx),
				travel_offset(spec.anchor, pop.travel, 1. - closing.at(pop.leave, Duration::ZERO, Travel::Place, window, cx)),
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

/// A pop-up card anchored to `trigger`, reading its bar-dark `.lh-popup` fill, stepped rim,
/// padding and width from the look's `card` tokens.
pub(crate) fn card<T>(
	id: impl Into<SharedString>,
	trigger: T,
	anchor: Anchor,
	body: impl FnOnce(PopupControl, &mut Window, &mut App) -> AnyElement,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement
where
	T: Selectable + IntoElement + 'static,
{
	let id = id.into();
	let reg_id = ElementId::Name(format!("reg:card:{id}").into());
	host(
		HostSpec { id, anchor, hang: false, on_open: None, on_key: None },
		trigger,
		move |control, _phase, window, cx| {
			let tokens = &cx.look().tokens;
			let look = &tokens.card;
			let max_w = (window.viewport_size().width - px(16.)).max(px(160.));
			let width = look.width.min(max_w);
			let rim = (look.rim != look.fill).then_some(look.rim);
			div()
				.id(reg_id)
				.relative()
				.w(width)
				.p(look.padding)
				.child(pixel::stepped_popup_backdrop(look.fill, rim, [SHEET_STEP; 4]))
				.child(body(control, window, cx))
				.test_support()
				.into_any_element()
		},
		window,
		cx,
	)
}
