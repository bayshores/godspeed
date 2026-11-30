//! Keys. A key is flat (a row, a tab or an icon key, with no fill at rest) or plain (an ordinary
//! key with words, on a fill of its own). Under the pointer its fill fades in with the look's hover
//! move; held down it steps to its pressed tone while its content sinks 1 pt, and both come back
//! with the look's press move. A picked key has its picked fill instead, unless a sliding fill behind
//! its list draws it. Every key takes the keys in its turn of the Tab order (`focus`). `hint` writes
//! an action's key as the short text shown beside it.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Interpolate as _, Selectable};
use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{AbsoluteLength, AnyElement, App, ClickEvent, DefiniteLength, Div, ElementId, FocusHandle, Hsla, MouseButton, Pixels, SharedString, StyleRefinement, TestSupportExt as _, Window, div, px};

use super::words::{Role, Words};
use super::{ctl, focus, keymap};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyKind {
	/// A row, tab or icon key on a page; picked, it has the look's `selected` fill.
	Flat,
	/// A flat word or tab on the dark bar/strip/popup, hovering in `tokens.bar.hover` on every theme.
	Bar,
	/// An ordinary key with words, on its own fill and crisp edge border.
	Plain,
	/// An ordinary key on a raised object, a step lighter than the object.
	OnRaised,
	/// The view's one main key.
	Main,
	/// A destructive confirmation key, such as Delete space.
	Danger,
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
	/// Its first child, at rest and while the pointer is over the key.
	lead: Option<(AnyElement, AnyElement)>,
	/// Its last child, the same way.
	end: Option<(AnyElement, AnyElement)>,
	/// Keep the `end` hover child mounted even when the pointer leaves, such as while its menu is open.
	keep_end: bool,
	children: Vec<AnyElement>,
	/// How much of its own fill and lift it shows, 0 to 1: a key whose fill fades away.
	fill_share: f32,
	/// Its corner, where it is not the look's key corner.
	corner: Option<Pixels>,
	/// Caller-owned solid rest fill (lit space tab, active bar word, pop-up key).
	custom_fill: Option<Hsla>,
	on_click: Option<OnClick>,
	tip: Option<SharedString>,
	/// Caller-owned focus handle when a parent control moves focus between its child keys directly.
	focus: Option<FocusHandle>,
}

impl Key {
	/// A key laid out as a row: its content in a line, centred down its height.
	pub(crate) fn new(id: ElementId, kind: KeyKind) -> Key {
		Key { id, kind, picked: false, slid: false, base: div().flex().items_center().flex_none().cursor_pointer(), lead: None, end: None, keep_end: false, children: Vec::new(), fill_share: 1., corner: None, custom_fill: None, on_click: None, tip: None, focus: None }
	}

	/// Uses `handle` instead of creating a separate keyed focus handle inside `Key::render`.
	pub(crate) fn with_focus(mut self, handle: FocusHandle) -> Key {
		self.focus = Some(handle);
		self
	}

	/// Rounds it by `corner` in place of the look's key corner.
	pub(crate) fn corner(mut self, corner: Pixels) -> Key {
		self.corner = Some(corner);
		self
	}

	/// Uses `color` as this key's solid surface fill instead of the default kind tones.
	pub(crate) fn fill(mut self, color: Hsla) -> Key {
		self.custom_fill = Some(color);
		self
	}

	/// Shows `share` of its own fill and lift.
	pub(crate) fn fill_share(mut self, share: f32) -> Key {
		self.fill_share = share;
		self
	}

	/// Its first child is `rest`, and `over` while the pointer is over the key or the keyboard's
	/// keys are in it: a per-row key that shows only then.
	pub(crate) fn lead(mut self, rest: impl IntoElement, over: impl IntoElement) -> Key {
		self.lead = Some((rest.into_any_element(), over.into_any_element()));
		self
	}

	/// Its last child is `rest`, and `over` while the pointer is over the key, as `lead`.
	pub(crate) fn end(mut self, rest: impl IntoElement, over: impl IntoElement) -> Key {
		self.end = Some((rest.into_any_element(), over.into_any_element()));
		self
	}

	/// Keeps the `end` hover child shown while `keep` is true, such as while its menu is open.
	pub(crate) fn keep_end(mut self, keep: bool) -> Key {
		self.keep_end = keep;
		self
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
		self.children.extend(elements);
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
	fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let look = cx.look();
		let (tokens, hover, press) = (&look.tokens, look.moves.hover, look.moves.press);
		let tones = match self.kind {
			KeyKind::Plain => tokens.keys.plain,
			KeyKind::OnRaised => tokens.keys.on_raised,
			KeyKind::Main => tokens.keys.main,
			KeyKind::Danger => crate::look::tokens::KeyTones {
				rest: tokens.status.wrong,
				hover: tokens.status.wrong.blend(tokens.text.max.opacity(0.20)),
				pressed: tokens.status.wrong.blend(tokens.surface.frame.opacity(0.16)),
			},
			KeyKind::Flat => tokens.keys.flat,
			KeyKind::Bar => crate::look::tokens::KeyTones { rest: tokens.bar.hover.opacity(0.), hover: tokens.bar.hover, pressed: tokens.bar.border },
		};
		let picked = if self.kind == KeyKind::Bar { tokens.bar.hover } else { tokens.surface.selected };
		let share = self.fill_share;
		let border_edge = matches!(self.kind, KeyKind::Plain | KeyKind::OnRaised).then_some(tokens.surface.edge.opacity(share));
		let radius = self.corner.unwrap_or(tokens.radius.key);
		let press_tint = tokens.surface.frame.opacity(0.12);
		let pointer = window.use_keyed_state(self.id.clone(), cx, |_, _| Pointer::default());
		let Pointer { over, held } = *pointer.read(cx);
		let keys = self.focus.unwrap_or_else(|| focus::handle(&self.id, window, cx));
		let shows_own = over || focus::within(&keys, window, cx);
		let custom_fill = self.custom_fill;
		let (fill, sink) = window.with_element_namespace(self.id.clone(), |window| {
			// A spring may pass its end; the content never rises above its place.
			let sink = motion::pressed(held, &press, window, cx).clamp(0., 1.);
			let fill = if let Some(solid) = custom_fill {
				solid.interpolate(&solid.blend(press_tint), sink).opacity(share)
			} else {
				let (target, mv) = match (self.picked, over) {
					(true, _) if self.slid => (tones.rest, hover.leave),
					(true, _) => (picked, hover.enter),
					(false, true) => (tones.hover, hover.enter),
					(false, false) => (tones.rest, hover.leave),
				};
				let fill = motion::to("fill", target, mv, Travel::Tone, window, cx);
				fill.interpolate(&tones.pressed, sink).opacity(share)
			};
			(fill, sink)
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
		// The extra room goes on top of the padding the key was given, so a key with room above its
		// content keeps it centred at rest.
		let given = match self.base.style().padding.top {
			Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(top))) => top,
			_ => px(0.),
		};
		let lead = self.lead.map(|(rest, under)| if shows_own { under } else { rest });
		let end = self.end.map(|(rest, under)| if shows_own || self.keep_end { under } else { rest });
		let id = self.id.clone();
		let mut key = self
			.base
			.children(lead)
			.children(self.children)
			.children(end)
			.id(self.id)
			.bg(fill)
			.rounded(radius)
			.when_some(border_edge, |el, color| el.border_1().border_color(color))
			.pt(given + px(2. * sink))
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
		focus::take_with(key.test_support(), &id, &keys, radius, window, cx)
	}
}

/// The key of the action `id` of the app's one list, as the short text shown beside it: "⌘⇧F" on
/// the Mac, "Ctrl+Shift+F" elsewhere, as today's `keyHintText` writes it.
pub(crate) fn hint(id: &str) -> Option<SharedString> {
	keymap::action(id).map(|action| written(action.key, cfg!(target_os = "macos")).into())
}

/// `key` as today's list writes it (`mod+shift+f`, `?`, `1-9`), in the Mac's glyphs or in words.
fn written(key: &str, mac: bool) -> String {
	let (mods, last) = key.rsplit_once('+').map_or((Vec::new(), key), |(mods, last)| (mods.split('+').collect(), last));
	let last = match last {
		"arrowup" => "↑".to_owned(),
		"arrowdown" => "↓".to_owned(),
		"arrowleft" => "←".to_owned(),
		"arrowright" => "→".to_owned(),
		"enter" => "↵".to_owned(),
		"tab" => "⇥".to_owned(),
		"escape" => "Esc".to_owned(),
		"space" => "Space".to_owned(),
		"scroll" => "Scroll".to_owned(),
		other => other.to_uppercase(),
	};
	let name = |modifier: &str| match (modifier, mac) {
		("mod", true) => "⌘",
		("mod", false) => "Ctrl",
		("alt", true) => "⌥",
		("alt", false) => "Alt",
		("shift", true) => "⇧",
		(_, _) => "Shift",
	};
	let mut parts: Vec<String> = mods.iter().map(|modifier| name(modifier).to_owned()).collect();
	parts.push(last);
	parts.join(if mac { "" } else { "+" })
}

/// An ordinary key with `words`, named `ctl:<page>:<thing>`.
pub(crate) fn plain(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Plain).h(tokens.size.key).px(tokens.space.key_side).child(Words::new(words, Role::Key, tokens.text.one).named(page, thing))
}

/// A quiet key with `words`: no fill at rest, its words in the supporting tone.
pub(crate) fn quiet(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Flat).h(tokens.size.key).px(px(10.)).child(Words::new(words, Role::Key, tokens.text.two).named(page, thing))
}

/// A key inside another key: a press on it is its own, so the outer key does not take it too.
pub(crate) fn own_press(key: Key) -> Div {
	div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(key)
}

/// The view's one main key, with `words` in the main key's tone.
pub(crate) fn main(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Main).h(tokens.size.key).px(tokens.space.key_side).child(Words::new(words, Role::Key, tokens.text.on_main).named(page, thing))
}

/// A red key for a destructive confirmation, such as Delete space.
pub(crate) fn danger(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Danger).h(tokens.size.key).px(tokens.space.key_side).child(Words::new(words, Role::Key, tokens.text.on_main).named(page, thing))
}

/// A square key with only an icon, which its tooltip names.
pub(crate) fn icon(page: &str, thing: &str, icon: IconName, tip: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Flat).size(tokens.size.bar_key).justify_center().tip(tip).child(Icon::new(icon).size(px(16.)).text_color(tokens.text.two))
}

/// A way to start, on Home and in "Start this space": its icon in `tint`, its name, cut when the row
/// is short of room, and its `line` at the row's end.
pub(crate) fn starter_row(page: &str, thing: &str, (icon, tint): (IconName, Hsla), (name, line): (SharedString, AnyElement), width: Pixels, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Flat)
		.w(width)
		.min_w_0()
		.h(tokens.size.starter_row)
		.px(px(12.))
		.gap(px(12.))
		.child(Icon::new(icon).size(px(16.)).flex_none().text_color(tint))
		.child(div().flex_1().min_w_0().flex().child(Words::new(name, Role::Body, tokens.text.one).named(page, thing).cut()))
		.child(line)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_key_is_written_as_today_writes_it_on_the_mac_and_elsewhere() {
		let both = |key: &str| (written(key, true), written(key, false));
		assert_eq!(both("mod+shift+f"), ("⌘⇧F".to_owned(), "Ctrl+Shift+F".to_owned()));
		assert_eq!(both("mod+,"), ("⌘,".to_owned(), "Ctrl+,".to_owned()));
		assert_eq!(both("?"), ("?".to_owned(), "?".to_owned()));
		assert_eq!(both("1-9"), ("1-9".to_owned(), "1-9".to_owned()), "one key, not two");
		assert_eq!(both("mod+scroll"), ("⌘Scroll".to_owned(), "Ctrl+Scroll".to_owned()));
		assert_eq!(both("f2"), ("F2".to_owned(), "F2".to_owned()));
		assert_eq!(written("arrowdown", true), "↓");
	}
}
