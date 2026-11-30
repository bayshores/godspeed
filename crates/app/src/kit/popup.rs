//! Anchored pop-ups: the shared host for menus and pop-up cards. Open, it hangs from its trigger
//! over the page (and over dialogs), takes the keys, closes on Esc or on a press outside and gives
//! the keys back where they were. It comes in with the look's pop move (fading in while moving 4 pt
//! toward its anchor) and leaves with its leave; under reduced motion both are a fade. While it
//! leaves it takes no keys and no presses, so what is under it is the learner's again at once.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::base::{Popup, Selectable};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, BoxShadow, Context, ElementId, Entity, FocusHandle, Global, KeyDownEvent, MouseButton, Pixels, Role, SharedString, TestSupportExt as _, WeakEntity, Window, div, px};

use crate::look::ActiveLook as _;
use crate::motion::Travel;
use crate::motion::moment::Moment;

/// The key context of a pop-up's trigger and its open surface, which GPUI Base binds Enter/Space
/// and Esc on.
const TRIGGER_CONTEXT: &str = "Popover";
const CONTENT_CONTEXT: &str = "PopoverContent";

/// Gap between a trigger and its pop-up.
const OFFSET: Pixels = px(4.);

/// An anchored pop-up's state, kept between frames by its id.
pub(crate) struct PopupState {
	open: bool,
	opened: Option<Moment>,
	closing: Option<Moment>,
	focus: FocusHandle,
	/// Where the keys were when the pop-up opened.
	back_to: Option<FocusHandle>,
	/// Latest open hook installed by `host`, run whenever the pop-up opens by any path.
	on_open: Option<OnAction>,
}

impl PopupState {
	fn new(cx: &mut App) -> PopupState {
		PopupState { open: false, opened: None, closing: None, focus: cx.focus_handle(), back_to: None, on_open: None }
	}

	pub(crate) fn is_open(&self) -> bool {
		self.open
	}

	/// True while open or playing its leave, so a trigger shown only on hover stays mounted.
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
		// Restore the keys only when they are still inside the pop-up, so a pick that already
		// focused a dialog or another page keeps its focus.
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

/// Weak registry of mounted pop-up states and their parent view ids, so event handlers outside
/// render (right-click, self-test) can open or query a pop-up without touching render-only window
/// methods.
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

/// Opens the pop-up `id` from outside its trigger, such as a right-click on a space row or the
/// self-test. Safe to call from event handlers outside render.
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

/// How far the pop-up moves from its rest place when opening: below its trigger it rises toward the
/// anchor, above it drops toward the anchor.
fn travel_offset(anchor: Anchor, travel: Pixels, near: f32) -> Pixels {
	let rest = travel * (1. - near);
	match anchor {
		Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => -rest,
		_ => rest,
	}
}

/// `shadows` scaled by `share`, so a fading surface does not show a dark slab under it.
pub(crate) fn faded_shadow(shadows: &[BoxShadow], share: f32) -> Vec<BoxShadow> {
	let alpha = share * share;
	shadows.iter().map(|shadow| BoxShadow { color: shadow.color.opacity(alpha), ..shadow.clone() }).collect()
}

/// Shared callback for pop-up, menu and notice actions.
pub(crate) type OnAction = Rc<dyn Fn(&mut Window, &mut App)>;
/// Key-down handler attached directly to an open pop-up's focused host.
pub(crate) type OnKey = Rc<dyn Fn(&KeyDownEvent, &PopupControl, &mut Window, &mut App)>;

/// What `host` needs to draw an anchored pop-up surface: its id, anchor corner, surface styling
/// closure, optional open hook, and optional key handler on the focused host.
pub(crate) struct HostSpec {
	pub(crate) id: SharedString,
	pub(crate) anchor: Anchor,
	/// Called whenever the pop-up opens, before focus moves in.
	pub(crate) on_open: Option<OnAction>,
	/// Called on key-down while the pop-up holds focus, ahead of keymap bindings.
	pub(crate) on_key: Option<OnKey>,
}

/// Anchors a pop-up surface to `trigger`, owning open/leave motion, focus capture and return, Esc
/// and outside press. `body` receives `(control, opacity, window, cx)` and builds the surface.
pub(crate) fn host<T>(
	spec: HostSpec,
	trigger: T,
	body: impl FnOnce(PopupControl, f32, &mut Window, &mut App) -> AnyElement,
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
		.offset(OFFSET)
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
				// If a press on the trigger while open already closed it via on_mouse_down_out,
				// leave it closed instead of reopening at once.
				if state.read(cx).is_open() == is_open {
					state.update(cx, |state, cx| state.toggle(window, cx));
					cx.notify(parent);
				}
			}
		});
	if !is_open && closing.is_none() {
		return popup.into_any_element();
	}
	let (opacity, offset_y) = match (is_open, opened, closing) {
		(true, Some(opened), _) => (
			opened.at(pop.enter, Duration::ZERO, Travel::Tone, window, cx),
			travel_offset(spec.anchor, pop.travel, opened.at(pop.enter, Duration::ZERO, Travel::Place, window, cx)),
		),
		(false, _, Some(closing)) => (1. - closing.at(pop.leave, Duration::ZERO, Travel::Tone, window, cx), px(0.)),
		_ => (1., px(0.)),
	};
	let control = PopupControl { state: state.clone(), parent };
	let surface = body(control.clone(), opacity, window, cx);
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

/// A pop-up card anchored to `trigger`, reading its fill, corner, padding, width and float shadow
/// from the look's `card` tokens. Clamps inside the window when the window is narrower than `width`.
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
		HostSpec { id, anchor, on_open: None, on_key: None },
		trigger,
		move |control, opacity, window, cx| {
			let tokens = &cx.look().tokens;
			let look = &tokens.card;
			let max_w = (window.viewport_size().width - px(16.)).max(px(160.));
			let width = look.width.min(max_w);
			div()
				.id(reg_id)
				.w(width)
				.p(look.padding)
				.bg(look.fill)
				.rounded(look.radius)
				.shadow(faded_shadow(&tokens.shadow.float, opacity))
				.child(body(control, window, cx))
				.test_support()
				.into_any_element()
		},
		window,
		cx,
	)
}
