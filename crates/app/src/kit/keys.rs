//! Keys in three clean ranks: solid high-contrast `Main`/`Danger` primary keys, tonal rounded
//! `Plain`/`OnRaised`/`OnPopup` secondary keys, and subtle `Quiet` word keys with a soft hover
//! wash, plus `Flat` rows/tabs and dark `Bar` words.
//! Every hover and press transition runs in 110 ms ease-out with zero bounce or layout shift.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::{ElementExt as _, Selectable};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, BoxShadow, ClickEvent, Div, ElementId, FocusHandle, Hsla, KeyBinding, Keystroke, MouseButton, Pixels, Role as A11yRole, SharedString, StyleRefinement, TestSupportExt as _, Toggled, Window, div, point, px};

use super::key_ranks::{KeySurface, RankInput, animate_key, inset_ring_color, rank_backdrops};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, TipPlace, Words};
use super::{ctl, focus, keymap};
use crate::look::ActiveLook as _;
use crate::look::tokens::{Keys, Plate};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyKind {
	/// A row, tab or icon key on a page; picked, it has the look's `selected` fill.
	Flat,
	/// A flat word or tab on the dark bar/strip/popup, hovering in `tokens.bar.hover`.
	Bar,
	/// A plain word key: transparent at rest, subtle rounded hover wash, gentle press.
	Quiet,
	/// A tonal secondary key: translucent rounded surface, no outer outline.
	Plain,
	/// A tonal secondary key on a raised sheet.
	OnRaised,
	/// A tonal secondary key in a dialog or pop-up, drawn in the bar's ink.
	OnPopup,
	/// The view's one primary action key: high-contrast solid rounded tile.
	Main,
	/// A red confirmation key for destructive actions.
	Danger,
	/// The primary action key in a dialog or pop-up, drawn in the bar's ink.
	MainOnPopup,
	/// A red confirmation key in a dialog or pop-up.
	DangerOnPopup,
}

impl KeyKind {
	/// The type role of this key's words: a tile's are heavier, as light words on a dark face read thinner.
	pub(crate) fn words_role(self) -> Role {
		if self.is_tile() { Role::MainKey } else { Role::Key }
	}

	/// Whether this kind is a solid primary or danger key.
	pub(crate) fn is_tile(self) -> bool {
		matches!(self, KeyKind::Main | KeyKind::Danger | KeyKind::MainOnPopup | KeyKind::DangerOnPopup)
	}

	/// The plate this kind is drawn as, from `keys`; none for a kind that is not a plate.
	pub(super) fn plate(self, keys: &Keys) -> Option<Plate> {
		match self {
			KeyKind::Plain => Some(keys.plain),
			KeyKind::OnRaised => Some(keys.on_raised),
			KeyKind::OnPopup => Some(keys.on_popup),
			KeyKind::Flat | KeyKind::Bar | KeyKind::Quiet | KeyKind::Main | KeyKind::Danger | KeyKind::MainOnPopup | KeyKind::DangerOnPopup => None,
		}
	}
}

/// Where the pointer is, kept for each key between frames.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Pointer {
	over: bool,
	held: bool,
}

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type WashContent = Box<dyn FnOnce(f32, &App) -> AnyElement>;

#[derive(IntoElement)]
pub(crate) struct Key {
	id: ElementId,
	kind: KeyKind,
	picked: bool,
	slid: bool,
	disabled: bool,
	pending: bool,
	small: bool,
	base: Div,
	lead: Option<(AnyElement, AnyElement)>,
	children: Vec<AnyElement>,
	fill_share: f32,
	corner: Option<Pixels>,
	custom_fill: Option<Hsla>,
	surface: Option<KeySurface>,
	wash_content: Option<WashContent>,
	row_accent: Option<Hsla>,
	on_click: Option<OnClick>,
	/// True on Windows' native Min/Max/Close keys, which let the OS handle mouse presses.
	system_mouse: bool,
	tip: Option<SharedString>,
	cut_tip: Option<(SharedString, SharedString, TipPlace)>,
	focus: Option<FocusHandle>,
	a11y_role: A11yRole,
	a11y_label: Option<SharedString>,
	a11y_expanded: Option<bool>,
	a11y_toggled: Option<Toggled>,
}

impl Key {
	/// A key laid out as a row: its content in a line, centred down its height.
	pub(crate) fn new(id: ElementId, kind: KeyKind) -> Key {
		Key {
			id,
			kind,
			picked: false,
			slid: false,
			disabled: false,
			pending: false,
			small: false,
			base: div().flex().items_center().flex_none(),
			lead: None,
			children: Vec::new(),
			fill_share: 1.,
			corner: None,
			custom_fill: None,
			surface: None,
			wash_content: None,
			row_accent: None,
			on_click: None,
			system_mouse: false,
			tip: None,
			cut_tip: None,
			focus: None,
			a11y_role: A11yRole::Button,
			a11y_label: None,
			a11y_expanded: None,
			a11y_toggled: None,
		}
	}

	/// Sets the AccessKit role exposed to screen readers (defaults to `Role::Button`).
	pub(crate) fn role(mut self, role: A11yRole) -> Key {
		self.a11y_role = role;
		self
	}

	/// Sets the explicit AccessKit label exposed to screen readers.
	pub(crate) fn aria_label(mut self, label: impl Into<SharedString>) -> Key {
		self.a11y_label = Some(label.into());
		self
	}

	/// Sets the AccessKit expanded state for disclosure/menu triggers.
	pub(crate) fn aria_expanded(mut self, expanded: bool) -> Key {
		self.a11y_expanded = Some(expanded);
		self
	}

	/// Sets the AccessKit toggled state for radio/toggle keys.
	pub(crate) fn aria_toggled(mut self, toggled: Toggled) -> Key {
		self.a11y_toggled = Some(toggled);
		self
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

	/// Uses translucent hover/open/pressed highlights tuned for a lit top-bar tab (`ink` = text
	/// color, `bg` = tab fill: white lift on colored spaces, ink wash on Dark/Paper Home).
	pub(crate) fn on_lit(mut self, ink: Hsla, bg: Hsla) -> Key {
		self.surface = Some(KeySurface::LitTab { ink, bg });
		self
	}

	/// Uses elevated hover/open/pressed highlights tuned for a floating dark pop-up (`floating_popup_fill`).
	pub(crate) fn on_floating_popup(mut self) -> Key {
		self.surface = Some(KeySurface::FloatingPopup);
		self
	}

	/// Uses translucent ink-wash hover/press tones for controls sitting inside a filled tonal well.
	pub(crate) fn on_well(mut self) -> Key {
		self.surface = Some(KeySurface::OnWell);
		self
	}

	/// Uses crisp hover/press lift for controls sitting inside a recessed `page_well`.
	pub(crate) fn on_page_well(mut self) -> Key {
		self.surface = Some(KeySurface::OnPageWell);
		self
	}

	/// Renders custom card/tab children that paint their own backdrop using the smoothed
	/// hover/press intensity (`0.0` rest, `1.0` hover, up to `1.4` pressed), keeping highlights
	/// strictly behind text and inside any rounded or stepped silhouette.
	pub(crate) fn content_with_wash(mut self, build: impl FnOnce(f32, &App) -> AnyElement + 'static) -> Key {
		self.wash_content = Some(Box::new(build));
		self
	}

	/// Shows a clamped tooltip from any pixel of this key only while the named cut `Words`
	/// (`cut_name`, `<page>:<thing>`) is actually truncated.
	pub(crate) fn cut_tip(mut self, tip: impl Into<SharedString>, cut_name: impl Into<SharedString>, place: TipPlace) -> Key {
		self.cut_tip = Some((tip.into(), cut_name.into(), place));
		self
	}

	/// Shows `share` of its own fill and lift.
	pub(crate) fn fill_share(mut self, share: f32) -> Key {
		self.fill_share = share;
		self
	}

	/// Disables interaction, dims to `0.48` (tiles) or `0.45` (other keys), and removes the pointer cursor.
	pub(crate) fn disabled(mut self, disabled: bool) -> Key {
		self.disabled = disabled;
		self
	}

	/// Holds the key in its depressed active state while its action or page load is pending.
	pub(crate) fn pending(mut self, pending: bool) -> Key {
		self.pending = pending;
		self
	}

	/// Uses the compact key metrics (30 px tall, 10 px side padding, 2 px lip or 3 px drop).
	pub(crate) fn small(mut self) -> Key {
		self.small = true;
		self.base = self.base.h(px(30.)).px(px(10.)).gap(px(6.));
		self
	}

	/// Draws a 4 px inset left bar in `color` on hover for pressable rows.
	pub(crate) fn row_accent(mut self, color: Hsla) -> Key {
		self.row_accent = Some(color);
		self
	}

	/// Its first child is `rest`, and `over` while the pointer or keyboard focus is on the key.
	pub(crate) fn lead(mut self, rest: impl IntoElement, over: impl IntoElement) -> Key {
		self.lead = Some((rest.into_any_element(), over.into_any_element()));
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

	/// Lets the OS handle mouse presses on this key (Windows' native Min/Max/Close keys).
	pub(crate) fn system_mouse(mut self) -> Key {
		self.system_mouse = true;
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

impl super::popup::Trigger for Key {
	fn opened(mut self) -> Key {
		self.tip = None;
		self.cut_tip = None;
		self
	}
}

impl RenderOnce for Key {
	fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let default_radius = if self.small { px(5.) } else { cx.look().tokens.radius.key };
		let radius = self.corner.unwrap_or(default_radius);
		let pointer = window.use_keyed_state(self.id.clone(), cx, |_, _| Pointer::default());
		let Pointer { over, held } = if self.disabled { Pointer::default() } else { *pointer.read(cx) };
		let pressed_down = !self.disabled && (held || self.pending);
		let keys = self.focus.clone().unwrap_or_else(|| focus::handle(&self.id, window, cx));
		let shows_own = !self.disabled && (over || focus::within(&keys, window, cx));
		let input = RankInput { id: &self.id, kind: self.kind, picked: self.picked, slid: self.slid, fill_share: self.fill_share, radius, custom_fill: self.custom_fill, surface: self.surface };
		let frame = animate_key(&input, over, pressed_down, window, cx);
		let backdrops = rank_backdrops(&input, &frame, cx);
		let (flex_dir, align_items, justify_content, gap, flex_wrap) = {
			let style = self.base.style();
			(
				style.flex_direction,
				std::mem::take(&mut style.align_items),
				std::mem::take(&mut style.justify_content),
				std::mem::take(&mut style.gap),
				std::mem::take(&mut style.flex_wrap),
			)
		};
		let lead = self.lead.map(|(rest, under)| if shows_own { under } else { rest });
		let id = self.id.clone();
		let plate = self.kind.plate(&cx.look().tokens.keys).is_some();
		// Keep outer padding constant across hover/press frames (no Taffy re-layout); shift only
		// the foreground content layer 1 px downward on press so the hit box stays anchored.
		let dy = frame.sink;
		// Stretch `content` across `self.base` so fixed-height / `.items_start()` / `.h_full()`
		// children see the key's full inner box while `content` applies the caller's alignment.
		self.base = self.base.items_stretch();
		let mut content = div().relative().flex().flex_grow(1.).flex_shrink(1.).min_w_0().min_h_0().top(px(dy));
		{
			let cs = content.style();
			cs.flex_direction = flex_dir;
			cs.align_items = align_items;
			cs.justify_content = justify_content;
			cs.gap = gap;
			cs.flex_wrap = flex_wrap;
		}
		let wash_t = if self.disabled { 0. } else { (frame.hover_t + 0.5 * frame.sink).min(1.4) };
		let has_wash = self.wash_content.is_some();
		let wash_child = self.wash_content.map(|build| build(wash_t, cx));
		let content = content.children(lead).children(self.children).children(wash_child);
		let mut key = self.base.relative().children(backdrops).child(content).id(self.id);
		let a11y_fallback = self.tip.clone().or_else(|| self.cut_tip.as_ref().map(|(t, _, _)| t.clone()));
		key = apply_a11y(key, self.a11y_role, self.a11y_label.or(a11y_fallback), self.picked, self.a11y_expanded, self.a11y_toggled);
		match self.kind {
			kind if kind.is_tile() => {}
			_ if plate => {}
			KeyKind::Quiet => {
				key = key.opacity(if self.disabled { 0.45 } else { 0.88 + 0.12 * frame.hover_t });
			}
			_ => {
				if !has_wash {
					key = key.bg(frame.fill).rounded(radius);
				}
				if let Some(accent) = self.row_accent
					&& frame.hover_t > 0.01
				{
					let bar = BoxShadow { color: accent.opacity(frame.hover_t), offset: point(px(3.), px(0.)), blur_radius: px(0.), spread_radius: px(0.), inset: true };
					key = key.shadow(vec![bar]);
				}
			}
		}
		let stop_drag = self.kind == KeyKind::Bar && !self.system_mouse && (self.on_click.is_some() || self.disabled);
		let mut key = wire_pointer(key, &pointer, self.disabled, stop_drag, cx);
		if self.disabled {
			if self.kind != KeyKind::Quiet {
				let alpha = if self.kind.is_tile() { 0.48 } else { 0.45 };
				key = key.opacity(alpha);
			}
			return key.aria_disabled(true).test_support().into_any_element();
		}
		if let Some(handler) = self.on_click {
			key = key.on_click(move |event, window, cx| handler(event, window, cx));
		}
		if let Some((tip, cut_name, place)) = self.cut_tip {
			key = key.tooltip(move |window, cx| match super::words::cut_anchor(&cut_name, window, cx) {
				Some(anchor) => super::words::placed_tooltip(tip.clone(), anchor, place, window, cx),
				None => super::words::empty_tooltip(cx),
			});
		} else if let Some(tip) = self.tip {
			if self.kind == KeyKind::Bar {
				let anchor = window.with_element_namespace(id.clone(), |window| window.use_keyed_state("bar-tip", cx, |_, _| Rc::new(Cell::new(None::<Bounds<Pixels>>))).read(cx).clone());
				let seen = anchor.clone();
				key = key.on_prepaint(move |bounds, _, _| seen.set(Some(bounds))).tooltip(move |window, cx| {
					if let Some(bounds) = anchor.get()
						&& let Some(bar_bottom) = super::popup::bar_edge(bounds, window, cx)
					{
						return super::words::placed_tooltip(tip.clone(), bounds, TipPlace::BelowBar(bar_bottom), window, cx);
					}
					Tooltip::new(tip.clone()).build(window, cx)
				});
			} else {
				key = key.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
			}
		}
		if self.kind == KeyKind::Bar && radius == px(0.) {
			focus::take_inset_with(key.test_support(), &id, &keys, inset_ring_color(self.surface, cx), window, cx).into_any_element()
		} else {
			focus::take_with(key.test_support(), &id, &keys, radius, window, cx).into_any_element()
		}
	}
}

/// Wires hover, press, and release listeners onto `key` so `Pointer.held` cannot stick across
/// child `stop_propagation`, mid-press disables, or mouse releases outside the window. When
/// `stop_drag` is true, a left press does not bubble up to a surrounding bar's window-drag band.
fn wire_pointer(key: gpui_kit::Stateful<Div>, pointer: &gpui_kit::Entity<Pointer>, disabled: bool, stop_drag: bool, cx: &mut App) -> gpui_kit::Stateful<Div> {
	let set = |change: fn(&mut Pointer)| {
		let pointer = pointer.clone();
		move |cx: &mut App| {
			pointer.update(cx, |pointer, cx| {
				let before = *pointer;
				change(pointer);
				if *pointer != before {
					cx.notify();
				}
			});
		}
	};
	let (enter, leave) = (set(|p| p.over = true), set(|p| p.over = false));
	// The pointer is tracked while the key is off too, so a key turned back on is lit only
	// when the pointer really is over it.
	let mut key = key.on_hover(move |over, _, cx| if *over { enter(cx) } else { leave(cx) });
	if disabled {
		if pointer.read(cx).held {
			pointer.update(cx, |pointer, _| pointer.held = false);
		}
		if stop_drag {
			key = key.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
		}
		return key;
	}
	let (down, up, up_out, release_move, release_exit) = (
		set(|p| p.held = true),
		set(|p| p.held = false),
		set(|p| p.held = false),
		set(|p| p.held = false),
		set(|p| {
			p.over = false;
			p.held = false;
		}),
	);
	key.cursor_pointer()
		.on_mouse_down(MouseButton::Left, move |_, _, cx| {
			if stop_drag {
				cx.stop_propagation();
			}
			down(cx);
		})
		.capture_any_mouse_up(move |event, _, cx| {
			if event.button == MouseButton::Left {
				up(cx);
			}
		})
		.on_mouse_up_out(MouseButton::Left, move |_, _, cx| up_out(cx))
		.on_mouse_move(move |event, _, cx| {
			if event.pressed_button != Some(MouseButton::Left) {
				release_move(cx);
			}
		})
		.on_mouse_exit(move |_, _, cx| release_exit(cx))
}

fn apply_a11y(
	key: gpui_kit::Stateful<Div>,
	role: A11yRole,
	label: Option<SharedString>,
	picked: bool,
	expanded: Option<bool>,
	toggled: Option<Toggled>,
) -> gpui_kit::Stateful<Div> {
	let mut key = key.role(role);
	if let Some(label) = label {
		key = key.aria_label(label);
	}
	if matches!(role, A11yRole::Tab | A11yRole::ListBoxOption | A11yRole::TreeItem) {
		key = key.aria_selected(picked);
	}
	if let Some(expanded) = expanded {
		key = key.aria_expanded(expanded);
	}
	if let Some(toggled) = toggled {
		key = key.aria_toggled(toggled);
	}
	key
}

/// The key of the action `id` of the app's one list, as the short text shown beside it.
pub(crate) fn hint(id: &str) -> Option<SharedString> {
	keymap::action(id).map(|action| written(action.key, cfg!(target_os = "macos")).into())
}

/// The key of the action `id` as one keycap using the top bar's capped scale (`tokens.bar_type`).
pub(crate) fn bar_keycap(id: &str, ink: Hsla, page: &str, thing: &str) -> Option<AnyElement> {
	Some(cap_with(hint(id)?, ink, true, page, thing))
}

/// One keycap (`KEYCAP`): a smooth rounded block of `ink` at 14 % with `words` in `ink` at 13 px.
pub(crate) fn cap(words: impl Into<SharedString>, ink: Hsla, page: &str, thing: &str) -> AnyElement {
	cap_with(words, ink, false, page, thing)
}

fn cap_with(words: impl Into<SharedString>, ink: Hsla, fixed: bool, page: &str, thing: &str) -> AnyElement {
	let label = Words::new(words, Role::Small, ink).upright().named(page, thing);
	let label = if fixed { label.fixed() } else { label };
	div()
		.relative()
		.flex_none()
		.flex()
		.items_center()
		.px(px(5.))
		.child(super::pixel::notched_backdrop(ink.opacity(0.14), None))
		.child(label)
		.into_any_element()
}

/// The keys of the action `id`, one name per key for a row of caps: `mod+shift+f` is `⌘`, `Shift`,
/// `F` on the Mac.
pub(crate) fn cap_names(id: &str) -> Vec<String> {
	keymap::action(id).map(|action| named(action.key, cfg!(target_os = "macos"))).unwrap_or_default()
}

/// A binding such as `mod+shift+f` split into its modifiers and its last key.
fn split(key: &str) -> (Vec<&str>, &str) {
	key.rsplit_once('+').map_or((Vec::new(), key), |(mods, last)| (mods.split('+').collect(), last))
}

fn named(key: &str, mac: bool) -> Vec<String> {
	let (mods, last) = split(key);
	// Shift, Return and Tab are spelled out on a cap of their own, where the short text uses signs.
	let word = |key: &str| match key {
		"shift" => Some("Shift".to_owned()),
		"enter" => Some(if mac { "Return" } else { "Enter" }.to_owned()),
		"tab" => Some("Tab".to_owned()),
		_ => None,
	};
	mods.iter()
		.map(|modifier| word(modifier).unwrap_or_else(|| modifier_name(modifier, mac).to_owned()))
		.chain(std::iter::once(word(last).unwrap_or_else(|| key_name(last))))
		.collect()
}

/// The key `binding` presses, as the short text shown beside a menu item; none for a binding of
/// several presses in turn.
pub(crate) fn binding_hint(binding: &KeyBinding) -> Option<SharedString> {
	let [press] = binding.keystrokes() else { return None };
	Some(pressed(press.inner(), cfg!(target_os = "macos")).into())
}

fn pressed(press: &Keystroke, mac: bool) -> String {
	let held = &press.modifiers;
	let mods: Vec<&str> = [
		(mac && held.control, "ctrl"),
		((mac && held.platform) || (!mac && held.control), "mod"),
		(held.alt, "alt"),
		(held.shift, "shift"),
	]
	.into_iter()
	.filter_map(|(on, name)| on.then_some(name))
	.collect();
	spelled(&mods, &press.key, mac)
}

fn written(key: &str, mac: bool) -> String {
	let (mods, last) = split(key);
	spelled(&mods, last, mac)
}

fn spelled(mods: &[&str], last: &str, mac: bool) -> String {
	let mut parts: Vec<String> = mods.iter().map(|modifier| modifier_name(modifier, mac).to_owned()).collect();
	parts.push(key_name(last));
	parts.join(if mac { "" } else { "+" })
}

fn key_name(key: &str) -> String {
	match key {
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
	}
}

fn modifier_name(modifier: &str, mac: bool) -> &'static str {
	match (modifier, mac) {
		("mod", true) => "⌘",
		("ctrl", true) => "⌃",
		("mod", false) => "Ctrl",
		("alt", true) => "⌥",
		("alt", false) => "Alt",
		("shift", true) => "⇧",
		(_, _) => "Shift",
	}
}

/// A plate key with `words`, named `ctl:<page>:<thing>`.
pub(crate) fn plain(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Plain).aria_label(words.clone()).h(tokens.size.key).px(px(18.)).child(Words::new(words, Role::Key, tokens.text.one).named(page, thing))
}

/// A quiet word key with `words`: transparent at rest, highlighter sweep on hover.
pub(crate) fn quiet(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Quiet).aria_label(words.clone()).h(tokens.size.key).px(px(10.)).child(Words::new(words, Role::Key, tokens.text.one).named(page, thing))
}

/// A plate key with a plus icon before its words, for actions like "+ Add a deadline".
pub(crate) fn plain_plus(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let ink = tokens.text.one;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Plain)
		.aria_label(words.clone())
		.h(tokens.size.key)
		.px(px(14.))
		.gap(px(8.))
		.child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.two))
		.child(Words::new(words, Role::Key, ink).named(page, thing))
}

/// The view's one main tile key, with `words` in the main key's ink.
pub(crate) fn main(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Main).aria_label(words.clone()).h(tokens.size.key).px(px(18.)).child(Words::new(words, Role::MainKey, tokens.text.on_main).named(page, thing))
}

/// Standard-height primary tile key filled in the space's color with dark `on_space` text.
pub(crate) fn space_main(page: &str, thing: &str, words: impl Into<SharedString>, color_index: usize, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let fill = tokens.spaces[color_index % tokens.spaces.len()].fill;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Main)
		.fill(fill)
		.aria_label(words.clone())
		.h(tokens.size.key)
		.px(px(18.))
		.child(Words::new(words, Role::MainKey, tokens.text.on_space).named(page, thing))
}

/// Large primary tile key (`48 px` high) filled in the space's color with dark `on_space` text.
pub(crate) fn big_space_main(page: &str, thing: &str, words: impl Into<SharedString>, color_index: usize, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let fill = tokens.spaces[color_index % tokens.spaces.len()].fill;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Main)
		.fill(fill)
		.aria_label(words.clone())
		.h(px(48.))
		.px(px(28.))
		.child(Words::new(words, Role::Section, tokens.text.on_space).named(page, thing).medium())
}

/// A big key of `kind`: 48 high with its legend at item size, for a page's
/// main action and the plate beside it.
pub(crate) fn big(kind: KeyKind, page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	// A page's tile; the pop-up tiles take their words from the bar (`dialog::main_key`).
	let tile = matches!(kind, KeyKind::Main | KeyKind::Danger);
	let ink = match kind {
		KeyKind::Danger => tokens.on_status(),
		KeyKind::Main => tokens.text.on_main,
		_ => tokens.text.one,
	};
	let words: SharedString = words.into();
	let label = Words::new(words.clone(), Role::Section, ink).named(page, thing);
	Key::new(ctl(page, thing), kind).aria_label(words).h(px(48.)).px(px(28.)).child(if tile { label.medium() } else { label })
}

/// A red tile key for a destructive confirmation, such as Delete space.
pub(crate) fn danger(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Danger).aria_label(words.clone()).h(tokens.size.key).px(px(18.)).child(Words::new(words, Role::MainKey, tokens.on_status()).named(page, thing))
}

/// A square key with a crisp pixel-art glyph, which its tooltip names.
pub(crate) fn icon(page: &str, thing: &str, glyph: impl Into<PixelIcon>, tip: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Flat).size(tokens.size.bar_key).justify_center().tip(tip).child(glyph.into().color(tokens.text.two))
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

	#[test]
	fn an_open_pop_up_takes_its_keys_tooltip_away() {
		use super::super::popup::Trigger as _;
		let key = Key::new(ctl("test", "plus"), KeyKind::Bar).tip("Study something new or add a space");
		assert!(key.tip.is_some());
		assert!(key.opened().tip.is_none(), "an open pop-up's key still shows its tooltip over it");
	}

	#[test]
	fn a_key_on_caps_has_one_name_per_key_as_today_spells_them() {
		let both = |key: &str| (named(key, true), named(key, false));
		assert_eq!(both("mod+shift+f"), (vec!["⌘".to_owned(), "Shift".into(), "F".into()], vec!["Ctrl".to_owned(), "Shift".into(), "F".into()]));
		assert_eq!(both("enter"), (vec!["Return".to_owned()], vec!["Enter".to_owned()]));
		assert_eq!(both("tab"), (vec!["Tab".to_owned()], vec!["Tab".to_owned()]));
		assert_eq!(both("1-9"), (vec!["1-9".to_owned()], vec!["1-9".to_owned()]), "one key, not two");
		assert_eq!(named("mod+scroll", true), vec!["⌘".to_owned(), "Scroll".into()]);
		assert_eq!(named("arrowdown", true), vec!["↓".to_owned()]);
	}

	#[test]
	fn a_bound_press_is_written_the_same_way() {
		fn both(press: &'static str) -> (String, String) {
			let press = Keystroke::parse(press).unwrap();
			(pressed(&press, true), pressed(&press, false))
		}
		assert_eq!(both("ctrl-shift-f").1, "Ctrl+Shift+F");
		assert_eq!(both("cmd-q").0, "⌘Q");
		assert_eq!(both("ctrl-cmd-f").0, "⌃⌘F");
		assert_eq!(both("ctrl-+").1, "Ctrl++", "a plus key is not taken for a joiner");
		assert_eq!(both("f11"), ("F11".to_owned(), "F11".to_owned()));
	}

	#[test]
	fn disabled_pending_and_small_flags_and_a11y_defaults_behave_consistently() {
		let key = Key::new(ctl("test", "k"), KeyKind::Main).disabled(true).pending(true).small().role(A11yRole::Tab).aria_label("Overview").aria_expanded(true);
		assert!(key.disabled && key.pending && key.small);
		assert_eq!(key.a11y_role, A11yRole::Tab);
		assert_eq!(key.a11y_label.as_deref(), Some("Overview"));
		assert_eq!(key.a11y_expanded, Some(true));
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn disabled_key_ignores_clicks_while_enabled_and_pending_keys_render_cleanly() {
		use std::cell::Cell;

		use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
		use gpui_kit::{AppContext as _, Context, Render, size};

		struct Probe {
			clicks: Rc<Cell<usize>>,
		}
		impl Render for Probe {
			fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let c1 = self.clicks.clone();
				let c2 = self.clicks.clone();
				div()
					.flex()
					.gap(px(8.))
					.p(px(16.))
					.child(main("probe", "off", "Save", cx).disabled(true).on_click(move |_, _, _| c1.set(c1.get() + 1)))
					.child(plain("probe", "wait", "Working", cx).pending(true).small())
					.child(quiet("probe", "ok", "Skip", cx).on_click(move |_, _, _| c2.set(c2.get() + 1)))
			}
		}
		let mut cx = crate::headless::context();
		let clicks = Rc::new(Cell::new(0));
		let c = clicks.clone();
		let (window, _) = crate::headless::open(&mut cx, size(px(400.), px(120.)), |_, cx| cx.new(|_| Probe { clicks: c }));
		cx.update_window(window, |_, window, cx| {
			window.render_frame(cx);
			let disabled = |id: ElementId| window.elements().into_iter().find(|element| element.path().last() == Some(&id)).and_then(|element| element.disabled());
			assert_eq!(disabled(ctl("probe", "off")), Some(true), "a disabled key must say so to assistive technology");
			assert_eq!(disabled(ctl("probe", "ok")), None, "an enabled key must not read as disabled");
			window.click(ctl("probe", "off"), cx);
			assert_eq!(clicks.get(), 0, "disabled key must not fire on_click");
			window.click(ctl("probe", "ok"), cx);
			assert_eq!(clicks.get(), 1, "quiet key must fire on_click");
		})
		.unwrap();
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_key_turned_back_on_is_lit_only_under_the_pointer() {
		use std::cell::Cell;

		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{AppContext as _, Context, Render, size};

		struct Probe {
			off: Rc<Cell<bool>>,
		}
		impl Render for Probe {
			fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let lit = div().id("probe-lit").child("lit").test_support();
				div()
					.p(px(16.))
					.child(quiet("probe", "hint", "Give me a hint", cx).lead(div().child("rest"), lit).disabled(self.off.get()).on_click(|_, _, _| {}))
					.child(div().id("probe-away").h(px(40.)).w(px(200.)).test_support())
			}
		}
		let mut cx = crate::headless::context();
		let off = Rc::new(Cell::new(false));
		let o = off.clone();
		let (window, _) = crate::headless::open(&mut cx, size(px(400.), px(160.)), |_, cx| cx.new(|_| Probe { off: o }));
		let mut step = |change: &dyn Fn(&mut Window, &mut App)| {
			cx.update_window(window, |_, window, cx| change(window, cx)).unwrap();
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			cx.update_window(window, |_, window, _| window.try_find("probe-lit").is_some()).unwrap()
		};
		assert!(step(&|window, cx| window.hover(ctl("probe", "hint"), cx)), "the pointer over the key lights it");
		off.set(true);
		assert!(!step(&|window, _| window.refresh()), "a key that is off is never lit");
		assert!(!step(&|window, cx| window.hover("probe-away", cx)), "the pointer leaves while the key is off");
		off.set(false);
		assert!(!step(&|window, _| window.refresh()), "turned back on with the pointer gone, the key is at rest");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn held_press_clears_on_capture_mouse_up_disabled_or_unpressed_move() {
		use std::cell::Cell;
		use std::time::Duration;

		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{AppContext as _, Context, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Render, size};

		struct Probe {
			off: Rc<Cell<bool>>,
		}
		impl Render for Probe {
			fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
				let child = div()
					.id("probe-child")
					.px(px(16.))
					.py(px(8.))
					.on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
					.child("Tap")
					.test_support();
				div()
					.p(px(16.))
					.child(
						Key::new(ctl("probe", "hold"), KeyKind::Flat)
							.h(px(40.))
							.px(px(12.))
							.disabled(self.off.get())
							.child(child)
							.on_click(|_, _, _| {}),
					)
			}
		}
		let mut cx = crate::headless::context();
		let off = Rc::new(Cell::new(false));
		let o = off.clone();
		let (window, _) = crate::headless::open(&mut cx, size(px(300.), px(120.)), |_, cx| cx.new(|_| Probe { off: o }));
		let advance = |cx: &mut gpui_kit::HeadlessAppContext| {
			for _ in 0..16 {
				cx.background_executor.advance_clock(Duration::from_millis(20));
				cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
			}
		};
		advance(&mut cx);
		let center = cx.update_window(window, |_, window, _| window.try_find("probe-child").unwrap().bounds().center()).unwrap();
		let child_top = |cx: &mut gpui_kit::HeadlessAppContext| cx.update_window(window, |_, window, _| f32::from(window.try_find("probe-child").unwrap().bounds().top())).unwrap();
		let rest_top = child_top(&mut cx);

		// Press down -> sinks ~1 px.
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: center, click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		advance(&mut cx);
		assert!(child_top(&mut cx) > rest_top + 0.5, "pressing down should depress the key");

		// Release over a child that calls stop_propagation() -> capture-phase mouse-up still clears held.
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: center, click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		advance(&mut cx);
		assert!((child_top(&mut cx) - rest_top).abs() < 0.25, "capture-phase mouse-up must release held even when a child stops propagation");

		// Press down, then move with pressed_button: None (released outside window) -> self-heals.
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: center, click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		advance(&mut cx);
		assert!(child_top(&mut cx) > rest_top + 0.5, "pressing down should depress again");
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: center, pressed_button: None, ..Default::default() }), cx);
		})
		.unwrap();
		advance(&mut cx);
		assert!((child_top(&mut cx) - rest_top).abs() < 0.25, "mouse move without left button held must clear stale held state");

		// Press down, disable mid-press, then re-enable -> must not resurrect held state.
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: center, click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		advance(&mut cx);
		off.set(true);
		cx.update_window(window, |_, window, _| window.refresh()).unwrap();
		advance(&mut cx);
		off.set(false);
		cx.update_window(window, |_, window, _| window.refresh()).unwrap();
		advance(&mut cx);
		assert!((child_top(&mut cx) - rest_top).abs() < 0.25, "disabling mid-press must clear held before re-enabling");
	}
}
