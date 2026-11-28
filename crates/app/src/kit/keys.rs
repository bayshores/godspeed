//! Keys. A key is flat (a row, a tab or an icon key, with no fill at rest) or plain (an ordinary
//! key with words, on a fill of its own). Under the pointer its fill fades in with the look's hover
//! move; held down it steps to its pressed tone while its content sinks 1 pt, and both come back
//! with the look's press move. A picked key has its picked fill instead, unless a sliding fill behind
//! its list draws it.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Interpolate as _, Selectable};
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Div, ElementId, MouseButton, SharedString, StyleRefinement, TestSupportExt as _, Window, div, px};

use super::ctl;
use super::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyKind {
	/// A row, tab or icon key on a page or in its head; picked, it has the look's `selected` fill.
	Flat,
	/// A row of the navigation; picked, it has the look's `nav_selected` fill.
	Nav,
	/// An ordinary key with words, on its own fill and the look's lift.
	Plain,
}

/// Where the pointer is, kept for each key between frames.
#[derive(Clone, Copy, Default)]
struct Pointer {
	over: bool,
	held: bool,
}

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct Key {
	id: ElementId,
	kind: KeyKind,
	picked: bool,
	/// Its picked fill is the sliding one behind its list, so its own stays clear while picked.
	slid: bool,
	base: Div,
	on_click: Option<OnClick>,
	tip: Option<SharedString>,
}

impl Key {
	/// A key laid out as a row: its content in a line, centred down its height.
	pub(crate) fn new(id: ElementId, kind: KeyKind) -> Key {
		Key { id, kind, picked: false, slid: false, base: div().flex().items_center().flex_none().cursor_pointer(), on_click: None, tip: None }
	}

	/// Picked as `picked`, with its picked fill drawn by the sliding fill behind its list.
	pub(crate) fn slid(mut self, picked: bool) -> Key {
		self.picked = picked;
		self.slid = true;
		self
	}

	pub(crate) fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Key {
		self.on_click = Some(Rc::new(handler));
		self
	}

	/// Names the key in a tooltip, after the Kit's wait.
	pub(crate) fn tip(mut self, tip: impl Into<SharedString>) -> Key {
		self.tip = Some(tip.into());
		self
	}
}

impl Styled for Key {
	fn style(&mut self) -> &mut StyleRefinement {
		self.base.style()
	}
}

impl ParentElement for Key {
	fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
		self.base.extend(elements);
	}
}

impl Selectable for Key {
	fn selected(mut self, selected: bool) -> Key {
		self.picked = selected;
		self
	}

	fn is_selected(&self) -> bool {
		self.picked
	}
}

impl RenderOnce for Key {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let look = cx.look();
		let (tokens, hover, press) = (&look.tokens, look.moves.hover, look.moves.press);
		// Each look's fill travels on its own, so a look switch draws the new look's fill at once.
		let fill_id = ElementId::Name(format!("fill:{}", look.kind.name()).into());
		let tones = if self.kind == KeyKind::Plain { tokens.keys.plain } else { tokens.keys.flat };
		let picked = if self.kind == KeyKind::Nav { tokens.surface.nav_selected } else { tokens.surface.selected };
		let (radius, lift) = (tokens.radius.key, if self.kind == KeyKind::Plain { tokens.shadow.lift.clone() } else { Vec::new() });
		let pointer = window.use_keyed_state(self.id.clone(), cx, |_, _| Pointer::default());
		let Pointer { over, held } = *pointer.read(cx);
		let (fill, sink) = window.with_element_namespace(self.id.clone(), |window| {
			// A spring may pass its end; the content never rises above its place.
			let sink = motion::pressed(held, &press, window, cx).clamp(0., 1.);
			let (target, mv) = match (self.picked, over) {
				(true, _) if self.slid => (tones.rest, hover.leave),
				(true, _) => (picked, hover.enter),
				(false, true) => (tones.hover, hover.enter),
				(false, false) => (tones.rest, hover.leave),
			};
			let fill = motion::to(fill_id, target, mv, Travel::Tone, window, cx);
			(fill.interpolate(&tones.pressed, sink), sink)
		});
		let set = move |change: fn(&mut Pointer)| {
			let pointer = pointer.clone();
			move |cx: &mut App| {
				pointer.update(cx, |pointer, cx| {
					change(pointer);
					cx.notify();
				});
			}
		};
		let (enter, leave, down, up, up_out) = (set(|p| p.over = true), set(|p| p.over = false), set(|p| p.held = true), set(|p| p.held = false), set(|p| p.held = false));
		// The content sinks by half its extra top room, since the key centres it in a fixed height.
		let mut key = self
			.base
			.id(self.id)
			.bg(fill)
			.rounded(radius)
			.shadow(lift)
			.pt(px(2. * sink))
			.on_hover(move |over, _, cx| if *over { enter(cx) } else { leave(cx) })
			.on_mouse_down(MouseButton::Left, move |_, _, cx| down(cx))
			.on_mouse_up(MouseButton::Left, move |_, _, cx| up(cx))
			.on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(cx));
		if let Some(handler) = self.on_click {
			key = key.on_click(move |event, window, cx| handler(event, window, cx));
		}
		if let Some(tip) = self.tip {
			key = key.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
		}
		key.test_support()
	}
}

/// An ordinary key with `words`, named `ctl:<page>:<thing>`.
pub(crate) fn plain(page: &str, thing: &str, words: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Plain).h(tokens.size.key).px(tokens.space.key_side).child(Words::new(words, Role::Key, tokens.text.one).named(page, thing))
}

/// A square key with only an icon, which its tooltip names.
pub(crate) fn icon(page: &str, thing: &str, icon: IconName, tip: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Flat).size(tokens.size.bar_key).justify_center().tip(tip).child(Icon::new(icon).size(px(16.)).text_color(tokens.text.two))
}
