//! Keys as glass: a `Tile` (lit when it is a view's one main action), a `Quiet` tile with no rim,
//! a `Row` in a list, a `Bar` row on the top bar's lit glass, a `BarTile` in the top bar, and a
//! deep red `Danger` tile. The pointer and a
//! press change their tone in 0.1 s, and a press squeezes them about their center.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::base::{ElementExt as _, Selectable};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ClickEvent, Div, ElementId, FocusHandle, Hsla, KeyBinding, Keystroke, MouseButton, Pixels, Role as A11yRole, SharedString, StyleRefinement, TestSupportExt as _, Toggled, Window, div, px};

use super::glass::{Squeeze, scaled};
use super::key_ranks::{RankInput, animate_key, lit_at_rest, washed_white};
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, TipPlace, Words, bar_width_of};
use super::press::Grip;
use super::{ctl, focus, keymap, press, says_open};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};

/// What a key is drawn as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum KeyKind {
	/// A glass tile: a key with words or an icon.
	Tile,
	/// A lesser action: a filled tile with no rim, still a button's shape.
	Quiet,
	/// A row in a list of like things: no fill at rest, the pointer or the open one lights it.
	Row,
	/// A row in the top bar: drawn as a row, it keeps the window draggable around it and opens its
	/// tip under the bar.
	Bar,
	/// A tile in the top bar: the glass tile, never lit, since the open tab is the bar's one lit
	/// thing. Like `Bar` it keeps the window draggable around it and opens its tip under the bar.
	BarTile,
	/// A destructive key: deep red glass.
	Danger,
	/// The space page's lesson tile: brighter glass with a trace of the space's color.
	Lesson,
}

impl KeyKind {
	fn in_bar(self) -> bool {
		matches!(self, KeyKind::Bar | KeyKind::BarTile)
	}
}

/// A key that cannot be pressed now shows this much of itself: quiet enough to read as inactive,
/// strong enough to stay legible over dark panel glass.
pub(crate) const DISABLED: f32 = 0.62;

type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type WashContent = Box<dyn FnOnce(f32, &App) -> AnyElement>;

/// Runs `act` on a press but not on a double-click's second one, as a `Key` does by itself: for a
/// part that is not a key.
pub(crate) fn once(act: impl Fn(&mut Window, &mut App) + 'static) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
	move |event, window, cx| {
		if event.click_count() < 2 {
			act(window, cx);
		}
	}
}

#[derive(IntoElement)]
pub(crate) struct Key {
	id: ElementId,
	kind: KeyKind,
	picked: bool,
	slid: bool,
	disabled: bool,
	pending: bool,
	list_row: bool,
	base: Div,
	lead: Option<(AnyElement, AnyElement)>,
	children: Vec<AnyElement>,
	fill_share: f32,
	/// The dim given by a row that keeps it across the key's own state, in place of its own move.
	dim: Option<f32>,
	hover_of: Option<ElementId>,
	corner: Option<Pixels>,
	custom_fill: Option<Hsla>,
	wash_content: Option<WashContent>,
	/// With `wash_content`, the key still draws its own glass.
	keeps_glass: bool,
	/// The box whose glass the key is one part of, which its press squeezes in its place.
	squeezes: Option<Rc<Cell<Squeeze>>>,
	on_click: Option<OnClick>,
	repeats: bool,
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

/// The name of the mark a lit key carries for the layout gate.
pub(crate) const LIT_MARK: &str = "lit";
/// The name of the mark a list row carries for the layout gate, which holds a row to a row's least
/// height, not a key's.
pub(crate) const ROW_MARK: &str = "list-row";
/// The start of the name of the mark a key with corners of its own carries for the layout gate,
/// its radius after it, so the gate can tell a pill: corners half its height or more.
pub(crate) const CORNER_MARK: &str = "corner:";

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
			list_row: false,
			base: div().flex().items_center().flex_none(),
			lead: None,
			children: Vec::new(),
			fill_share: 1.,
			dim: None,
			hover_of: None,
			corner: None,
			custom_fill: None,
			wash_content: None,
			keeps_glass: false,
			squeezes: None,
			on_click: None,
			repeats: false,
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

	/// Renders custom card/tab children that paint their own backdrop using the smoothed
	/// hover/press intensity (`0.0` rest, `1.0` hover, up to `1.4` pressed), keeping highlights
	/// strictly behind text and inside any rounded or stepped silhouette.
	pub(crate) fn content_with_wash(mut self, build: impl FnOnce(f32, &App) -> AnyElement + 'static) -> Key {
		self.wash_content = Some(Box::new(build));
		self
	}

	/// Like `content_with_wash`, but the key keeps its own glass: a part inside it (the large words'
	/// arrow tile) answers the key's hover and press as well.
	pub(crate) fn part_with_wash(mut self, build: impl FnOnce(f32, &App) -> AnyElement + 'static) -> Key {
		self.keeps_glass = true;
		self.content_with_wash(build)
	}

	/// A key that is all picture: the pointer and a press show as white over it, drawn by `shape` in
	/// that tone (a box that fills the key and takes its corners).
	pub(crate) fn white_wash(self, shape: impl FnOnce(Hsla) -> AnyElement + 'static) -> Key {
		self.content_with_wash(move |wash, cx| shape(washed_white(wash, cx)))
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

	/// Draws the key at `dim`, which its row moves, rather than moving its own to `DISABLED`.
	pub(crate) fn dims(mut self, dim: f32) -> Key {
		self.dim = Some(dim);
		self
	}

	/// Moves its hover and press on from where the key `of` left them, so a copy of a key that was
	/// answered under the pointer lets go of its white over the look's hover move, not at once.
	pub(crate) fn lets_go_as(mut self, of: ElementId) -> Key {
		self.hover_of = Some(of);
		self
	}

	/// Disables interaction, dims the key to `DISABLED`, and removes the pointer cursor.
	pub(crate) fn disabled(mut self, disabled: bool) -> Key {
		self.disabled = disabled;
		self
	}

	/// A key on its way out with the words it stands among, or one that is only a heading while
	/// something else holds: drawn as it stood, taking no press, focus or tip. Call it after
	/// `disabled`, so a key that was dim keeps its dim.
	pub(crate) fn leaving(self, leaving: bool) -> Key {
		if leaving {
			let dim = if self.disabled { DISABLED } else { 1. };
			self.disabled(true).dims(dim)
		} else {
			self
		}
	}

	/// An on/off key: while on it shows pressed, never lit, as a `⋮` while its menu is open, and
	/// screen readers hear whether it is on.
	pub(crate) fn on(mut self, on: bool) -> Key {
		self.pending = on;
		self.a11y_toggled = Some(if on { Toggled::True } else { Toggled::False });
		self
	}

	/// Holds the key in its depressed active state while its action or page load is pending.
	pub(crate) fn pending(mut self, pending: bool) -> Key {
		self.pending = pending;
		self
	}

	/// A row in a list of like things, which is not a key: it runs its list's width and keeps the
	/// height its list gives it, at least a list row's least, by the owner's decision. An item chip's
	/// words and ×, and a file row's More key, are rows too, as tall as what holds them.
	pub(crate) fn list_row(mut self) -> Key {
		self.list_row = true;
		self
	}

	/// A key in a row, a line of text or a card's corner: a quiet key's narrower sides.
	pub(crate) fn snug(mut self) -> Key {
		self.base = self.base.px(px(10.)).gap(px(6.));
		self
	}

	/// A key inside a row or a field, as tall as what holds it: it stretches across the holder and
	/// reaches over `reach`, the holder's room above and below its parts.
	pub(crate) fn held(mut self, reach: Pixels) -> Key {
		self.base = self.base.h_auto().self_stretch().my(-reach);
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

	/// Its press squeezes the box around it (`glass::squeezed_as`) and not the key alone: for a key
	/// that is one part of a larger glass, so the glass and the key move as one.
	pub(crate) fn squeezes(mut self, outer: Rc<Cell<Squeeze>>) -> Key {
		self.squeezes = Some(outer);
		self
	}

	pub(crate) fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Key {
		self.on_click = Some(Rc::new(handler));
		self
	}

	/// Takes every press of a fast run: for a key that steps a count, a page or a zoom.
	pub(crate) fn repeats(mut self) -> Key {
		self.repeats = true;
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
	/// While its pop-up is open the key shows pressed, never lit, whether or not it was picked:
	/// lit is only for the one main action of a view. Its tip goes, and the name the tip gave stays.
	fn opened(mut self, open: bool) -> Key {
		self.a11y_expanded = Some(open);
		if !open {
			return self;
		}
		self.cut_tip = None;
		let tip = self.tip.take();
		self.a11y_label = self.a11y_label.or(tip);
		self.picked = false;
		self.pending = true;
		self
	}
}

impl RenderOnce for Key {
	fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		// No key is smaller than a key: one that sets no height of its own is at least a key high.
		let style = self.base.style();
		if style.size.height.is_none() && style.min_size.height.is_none() {
			self.base = self.base.min_h(cx.look().tokens.size.key);
		}
		let radius = self.corner.unwrap_or(cx.look().tokens.radius.key);
		let pointer = window.use_keyed_state(self.id.clone(), cx, |_, _| Grip::default());
		let grip = if self.disabled { Grip::default() } else { *pointer.read(cx) };
		let over = grip.over();
		let pressed_down = !self.disabled && (grip.pressed() || self.pending);
		let keys = self.focus.clone().unwrap_or_else(|| focus::handle(&self.id, window, cx));
		let shows_own = !self.disabled && (over || focus::within(&keys, window, cx));
		let input = RankInput { id: self.hover_of.as_ref().unwrap_or(&self.id), kind: self.kind, picked: self.picked, slid: self.slid, fill_share: self.fill_share, radius, custom_fill: self.custom_fill };
		let lit = lit_at_rest(&input);
		let frame = animate_key(&input, over, pressed_down, window, cx);
		let mut scale = press::scale(frame.press, cx);
		if let Some(outer) = &self.squeezes {
			outer.set(scale);
			scale = Squeeze::default();
		}
		// A key that draws its own wash draws its own surface too, so the glass stays away, unless it
		// keeps it.
		let backdrop = (self.wash_content.is_none() || self.keeps_glass).then(|| scaled(super::glass::backdrop(frame.glass), scale));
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
		// Stretch `content` across `self.base` so fixed-height / `.items_start()` / `.h_full()`
		// children see the key's full inner box while `content` applies the caller's alignment.
		self.base = self.base.items_stretch();
		let mut content = div().relative().flex().flex_grow(1.).flex_shrink(1.).min_w_0().min_h_0();
		{
			let cs = content.style();
			cs.flex_direction = flex_dir;
			cs.align_items = align_items;
			cs.justify_content = justify_content;
			cs.gap = gap;
			cs.flex_wrap = flex_wrap;
		}
		let wash_t = if self.disabled { 0. } else { (frame.hover_t + 0.5 * frame.press).min(1.4) };
		let wash_child = self.wash_content.map(|build| build(wash_t, cx));
		let content = content.children(lead).children(self.children).children(wash_child);
		// The layout gate finds a lit key by this mark, wherever a `Key` takes the lit glass. It does not
		// see a box that paints the lit glass itself (the lesson's choice plates) or a sliding fill.
		let lit_mark = lit.then(|| div().id(LIT_MARK).absolute().test_support());
		let row_mark = self.list_row.then(|| div().id(ROW_MARK).absolute().test_support());
		let corner_mark = self.corner.map(|corner| div().id(ElementId::Name(format!("{CORNER_MARK}{}", f32::from(corner)).into())).absolute().test_support());
		let mut key = self.base.relative().children(backdrop).child(scaled(content, scale)).children(lit_mark).children(row_mark).children(corner_mark).id(self.id);
		let a11y_fallback = self.tip.clone();
		key = apply_a11y(key, self.a11y_role, self.a11y_label.or(a11y_fallback), self.picked, self.a11y_expanded, self.a11y_toggled);
		let stop_drag = self.kind.in_bar() && !self.system_mouse && (self.on_click.is_some() || self.disabled);
		let mut key = wire_pointer(key, &pointer, self.disabled, stop_drag, cx);
		// Switched off or on, it dims or brightens on the look's key move, never in one frame.
		let dim = self.dim.unwrap_or_else(|| window.with_element_namespace(id.clone(), |window| motion::to("off", if self.disabled { DISABLED } else { 1. }, cx.look().moves.key, Travel::Tone, window, cx)));
		if dim < 1. {
			key = key.opacity(dim);
		}
		if self.disabled {
			return key.aria_disabled(true).test_support().into_any_element();
		}
		if let Some(handler) = self.on_click {
			let repeats = self.repeats;
			key = key.on_click(move |event, window, cx| {
				// What a double-click's first press brought up may stand in the same place by its second.
				if repeats || event.click_count() < 2 {
					handler(event, window, cx);
				}
			});
		}
		// A tip shows after a wait that starts when the pointer arrives, and a press in the wait may
		// change what the key does: the tip reads the key's words of the latest frame as it opens.
		let words_now = |tip: SharedString, window: &mut Window, cx: &mut App| {
			let words = window.with_element_namespace(id.clone(), |window| window.use_keyed_state("tip-words", cx, |_, _| Rc::new(RefCell::new(SharedString::default()))).read(cx).clone());
			words.replace(tip);
			words
		};
		if let Some((tip, cut_name, place)) = self.cut_tip {
			let words = words_now(tip, window, cx);
			key = key.tooltip(move |window, cx| match super::words::cut_anchor(&cut_name, window, cx) {
				Some(anchor) => super::words::placed_tooltip(words.borrow().clone(), anchor, place, window, cx),
				None => super::words::empty_tooltip(cx),
			});
		} else if let Some(tip) = self.tip {
			let words = words_now(tip, window, cx);
			// The tip clears the key itself, so it never lies on the sign it explains.
			let anchor = window.with_element_namespace(id.clone(), |window| window.use_keyed_state("tip-key", cx, |_, _| Rc::new(Cell::new(None::<Bounds<Pixels>>))).read(cx).clone());
			let seen = anchor.clone();
			let in_bar = self.kind.in_bar();
			key = key.on_prepaint(move |bounds, _, _| seen.set(Some(bounds))).tooltip(move |window, cx| {
				let bounds = anchor.get().unwrap_or_default();
				if in_bar && let Some(bar_bottom) = super::popup::bar_edge(bounds, window, cx) {
					return super::words::bar_key_tooltip(words.borrow().clone(), bounds, anchor.clone(), bar_bottom, cx);
				}
				super::words::placed_tooltip(words.borrow().clone(), bounds, TipPlace::Default, window, cx)
			});
		}
		if self.kind == KeyKind::Bar && radius == px(0.) {
			focus::take_inset_with(key.test_support(), &id, &keys, None, window, cx).into_any_element()
		} else {
			focus::take_with(key.test_support(), &id, &keys, radius, window, cx).into_any_element()
		}
	}
}

/// Wires hover and the shared press (`press::wire`) onto `key`, so the key's `held` cannot stick across
/// child `stop_propagation`, mid-press disables, or mouse releases outside the window. When
/// `stop_drag` is true, a left press does not bubble up to a surrounding bar's window-drag band.
fn wire_pointer(key: gpui_kit::Stateful<Div>, pointer: &gpui_kit::Entity<Grip>, disabled: bool, stop_drag: bool, cx: &mut App) -> gpui_kit::Stateful<Div> {
	let (hover, exit) = (pointer.clone(), pointer.clone());
	// The pointer is tracked while the key is off too, so a key turned back on is lit only
	// when the pointer really is over it.
	let mut key = key.on_hover(move |on, _, cx| press::set(&hover, |grip, on| grip.over = on, *on, cx));
	if disabled {
		if pointer.read(cx).held {
			pointer.update(cx, |pointer, _| pointer.held = false);
		}
		if stop_drag {
			key = key.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
		}
		return key;
	}
	press::wire_grip(key.cursor_pointer(), pointer, stop_drag).on_mouse_exit(move |_, _, cx| press::set(&exit, |grip, on| grip.over = on, false, cx))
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
		key = says_open(key, expanded);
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

/// The room a keycap of the action `id` takes in the bar: its key's words and the cap's padding.
pub(crate) fn bar_keycap_width(id: &str, window: &Window, cx: &App) -> f32 {
	hint(id).map_or(0., |words| f32::from(bar_width_of(&words, Role::Small, false, window, cx)) + 2. * CAP_PAD)
}

/// A keycap's room left and right of its words.
const CAP_PAD: f32 = 5.;

/// One keycap (`KEYCAP`): a smooth rounded block of `ink` at 12 % with `words` in `ink` at 13 px.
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
		.px(px(CAP_PAD))
		.child(super::pixel::notched_backdrop(ink.opacity(0.12), None))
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

/// The room a tile key keeps on each side of its words.
pub(crate) const TILE_PAD_X: f32 = 18.;

/// A glass tile key with `words`, named `ctl:<page>:<thing>`.
pub(crate) fn plain(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Tile).aria_label(words.clone()).h(tokens.size.key).px(px(TILE_PAD_X)).child(Words::new(words, Role::Key, tokens.text.one).named(page, thing))
}

/// A tile key without a rim, with `words`, for a lesser action beside a plain one.
pub(crate) fn quiet(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Quiet).aria_label(words.clone()).h(tokens.size.key).px(px(10.)).child(Words::new(words, Role::Key, tokens.text.one).named(page, thing))
}

/// The × alone on a glass tile a key high, named `ctl:<page>:<thing>`, at the right end of a
/// dialog's, a card's or a pane's head.
pub(crate) fn close(page: &str, thing: &str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Tile)
		.size(tokens.size.key)
		.justify_center()
		.tip("Close")
		.aria_label("Close")
		.child(PixelIcon::new(PixelGlyph::Close).size(px(12.)).color(tokens.text.one))
}

/// A square glass tile that steps a number: its − or its +.
pub(crate) fn sign(page: &str, thing: &str, sign: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Tile).repeats().aria_label(sign).size(tokens.size.key).justify_center().child(Words::new(sign, Role::Key, tokens.text.one).named(page, thing))
}

/// The view's one main action: the lit tile, in a space or not, on a page or in a dialog.
pub(crate) fn main(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Tile)
		.selected(true)
		.aria_label(words.clone())
		.h(tokens.size.key)
		.px(px(TILE_PAD_X))
		.child(Words::new(words, Role::MainKey, tokens.text.on_main).named(page, thing))
}

/// A page's large main action (`size.big_key` high), lit as `main`.
pub(crate) fn big_main(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	big(KeyKind::Tile, page, thing, words, cx).selected(true)
}

/// A big key of `kind`: `size.big_key` high with its legend at item size, for a page's main action
/// and the key beside it.
pub(crate) fn big(kind: KeyKind, page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let tile = matches!(kind, KeyKind::Tile | KeyKind::Danger);
	let ink = if kind == KeyKind::Danger { tokens.text.max } else { tokens.text.one };
	let words: SharedString = words.into();
	let label = Words::new(words.clone(), Role::Section, ink).named(page, thing);
	Key::new(ctl(page, thing), kind).aria_label(words).h(tokens.size.big_key).px(px(28.)).child(if tile { label.medium() } else { label })
}

/// A red tile key for a destructive confirmation, such as Delete space.
pub(crate) fn danger(page: &str, thing: &str, words: impl Into<SharedString>, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let words: SharedString = words.into();
	Key::new(ctl(page, thing), KeyKind::Danger).aria_label(words.clone()).h(tokens.size.key).px(px(TILE_PAD_X)).child(Words::new(words, Role::MainKey, tokens.text.max).named(page, thing))
}

/// A square key with a crisp pixel-art glyph, which its tooltip names.
pub(crate) fn icon(page: &str, thing: &str, glyph: impl Into<PixelIcon>, tip: &'static str, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl(page, thing), KeyKind::Row).size(tokens.size.key).justify_center().tip(tip).child(glyph.into().color(tokens.text.two))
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
		let shut = key.opened(false);
		assert!(shut.tip.is_some() && shut.a11y_expanded == Some(false));
		let open = shut.opened(true);
		assert!(open.tip.is_none(), "an open pop-up's key still shows its tooltip over it");
		assert_eq!(open.a11y_label.as_deref(), Some("Study something new or add a space"), "an open pop-up's key lost its name");
		assert_eq!(open.a11y_expanded, Some(true));
	}

	#[test]
	fn every_key_shows_pressed_and_not_lit_while_its_pop_up_is_open() {
		use super::super::popup::Trigger as _;
		use gpui_kit::base::Selectable as _;
		// The pop-up's host picks its trigger while open, then tells it it is open.
		for kind in [KeyKind::Bar, KeyKind::Tile, KeyKind::Row, KeyKind::Quiet] {
			let open = Key::new(ctl("test", "more"), kind).selected(true).opened(true);
			assert!(!open.picked && open.pending, "a {kind:?} key whose pop-up is open is lit");
		}
	}

	#[test]
	fn an_on_key_shows_pressed_and_not_lit() {
		let on = Key::new(ctl("test", "on"), KeyKind::Tile).on(true);
		assert!(!on.picked && on.pending && on.a11y_toggled == Some(Toggled::True), "an on key must show pressed and say it is on");
		let off = Key::new(ctl("test", "off"), KeyKind::Tile).on(false);
		assert!(!off.pending && off.a11y_toggled == Some(Toggled::False), "an off key must rest and say it is off");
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
	fn disabled_pending_and_a11y_defaults_behave_consistently() {
		let key = Key::new(ctl("test", "k"), KeyKind::Tile).disabled(true).pending(true).role(A11yRole::Tab).aria_label("Overview").aria_expanded(true);
		assert!(key.disabled && key.pending);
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
					.child(plain("probe", "wait", "Working", cx).pending(true).snug())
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
	fn a_tip_names_what_the_key_does_now_after_a_press_in_its_wait() {
		use std::cell::Cell;
		use std::time::Duration;

		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{AppContext as _, Context, Render, size};

		struct Probe {
			open: Rc<Cell<bool>>,
		}
		impl Render for Probe {
			fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let open = self.open.clone();
				let tip = if open.get() { "Fold" } else { "Show the whole note" };
				div()
					.p(px(16.))
					.flex()
					.gap(px(8.))
					.child(plain("probe", "note", "Note", cx).tip(tip).on_click(move |_, _, _| open.set(!open.get())))
					.child(div().id("probe-away").h(px(40.)).w(px(200.)).test_support())
			}
		}
		let mut cx = crate::headless::context();
		let open = Rc::new(Cell::new(false));
		let o = open.clone();
		let (window, _) = crate::headless::open(&mut cx, size(px(480.), px(240.)), |_, cx| cx.new(|_| Probe { open: o }));
		// Does `act`, waits past the tip's delay, and gives the width of the tip then shown; then takes
		// the pointer away until no tip is left.
		let mut tip_after = |act: &dyn Fn(&mut Window, &mut App)| {
			cx.update_window(window, |_, window, cx| act(window, cx)).unwrap();
			cx.update_window(window, |_, window, cx| {
				window.refresh();
				window.render_frame(cx);
			})
			.unwrap();
			cx.background_executor.advance_clock(Duration::from_secs(2));
			cx.run_until_parked();
			let card = ElementId::Name("cut-tip:card".into());
			let width = cx
				.update_window(window, |_, window, cx| {
					window.render_frame(cx);
					window.try_find(card.clone()).map(|tip| tip.bounds().size.width)
				})
				.unwrap();
			cx.update_window(window, |_, window, cx| {
				window.hover("probe-away", cx);
				window.render_frame(cx);
			})
			.unwrap();
			cx.background_executor.advance_clock(Duration::from_secs(2));
			cx.run_until_parked();
			let gone = cx
				.update_window(window, |_, window, cx| {
					window.render_frame(cx);
					window.try_find(card.clone()).is_none()
				})
				.unwrap();
			assert!(gone, "the tip stays after the pointer left its key");
			width
		};
		let hover = |window: &mut Window, cx: &mut App| window.hover(ctl("probe", "note"), cx);
		let shut = tip_after(&hover).expect("the tip shows after its wait");
		open.set(true);
		let opened = tip_after(&hover).expect("the tip shows after its wait");
		assert!(opened < shut, "the two tips are told apart by their width");
		open.set(false);
		let pressed = tip_after(&|window, cx| {
			hover(window, cx);
			window.click(ctl("probe", "note"), cx);
		});
		assert_eq!(pressed, Some(opened), "a press in the tip's wait leaves it naming what the key did when the pointer arrived");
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
					.size_full()
					.bg(gpui_kit::black())
					.p(px(16.))
					.child(
						Key::new(ctl("probe", "hold"), KeyKind::Row)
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
		// How light the key's fill is just inside its left edge: a held key is whiter.
		let child_top = |cx: &mut gpui_kit::HeadlessAppContext| {
			let picture = crate::headless::capture(cx, window);
			let pixel = picture.image.get_pixel((20. * picture.scale) as u32, (36. * picture.scale) as u32);
			pixel.0[..3].iter().map(|c| f32::from(*c)).sum::<f32>() / 30.
		};
		// The pointer over the key, not held: the tone a release returns to.
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: center, pressed_button: None, ..Default::default() }), cx);
		})
		.unwrap();
		advance(&mut cx);
		let rest_top = child_top(&mut cx);

		// Press down -> the key whitens.
		cx.update_window(window, |_, window, cx| {
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: center, click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		advance(&mut cx);
		let held_top = child_top(&mut cx);
		assert!(held_top > rest_top + 0.5, "pressing down should depress the key: {rest_top} {held_top}");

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
		let moved = child_top(&mut cx);
		assert!(moved < rest_top + 0.25, "mouse move without left button held must clear stale held state: {rest_top} {moved}");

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
		assert!(child_top(&mut cx) < rest_top + 0.25, "disabling mid-press must clear held before re-enabling");
	}

	/// A 200 by 40 plain key with `words` on black, at the window's top left past 16 of room.
	#[cfg(target_os = "macos")]
	struct WideKey {
		words: &'static str,
	}

	#[cfg(target_os = "macos")]
	impl gpui_kit::Render for WideKey {
		fn render(&mut self, _: &mut Window, cx: &mut gpui_kit::Context<Self>) -> impl IntoElement {
			let tokens = &cx.look().tokens;
			div().size_full().bg(gpui_kit::black()).p(px(16.)).child(
				Key::new(ctl("probe", "wide"), KeyKind::Tile)
					.w(px(200.))
					.h(px(40.))
					.px(px(16.))
					.child(Words::new(self.words, Role::Key, tokens.text.one).named("probe", "wide-words").cut())
					.on_click(|_, _, _| {}),
			)
		}
	}

	#[cfg(target_os = "macos")]
	fn wide_key(words: &'static str) -> (gpui_kit::HeadlessAppContext, gpui_kit::AnyWindowHandle) {
		use gpui_kit::AppContext as _;
		use gpui_kit::test::TestWindowExt as _;
		let mut cx = crate::headless::context();
		let (window, _) = crate::headless::open(&mut cx, gpui_kit::size(px(300.), px(80.)), |_, cx| cx.new(|_| WideKey { words }));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		(cx, window)
	}

	/// The first and last columns of the key's middle row lighter than the black around it.
	#[cfg(target_os = "macos")]
	fn key_edges(cx: &mut gpui_kit::HeadlessAppContext, window: gpui_kit::AnyWindowHandle, name: &str) -> (u32, u32) {
		let picture = crate::headless::picture(cx, window, name);
		let row = (36. * picture.scale) as u32;
		let lit: Vec<u32> = (0..picture.image.width()).filter(|x| picture.image.get_pixel(*x, row).0[..3].iter().any(|c| *c > 6)).collect();
		(lit[0], *lit.last().unwrap())
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn a_pressed_key_squeezes_about_its_center_and_keeps_its_box() {
		use std::time::Duration;

		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{MouseDownEvent, PlatformInput, point};
		let (mut cx, window) = wide_key("Save");
		let rest = key_edges(&mut cx, window, "key-press-rest");
		let laid = cx.update_window(window, |_, window, _| window.find(ctl("probe", "wide")).bounds()).unwrap();
		cx.update_window(window, |_, window, cx| {
			let at = point(px(116.), px(36.));
			window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, click_count: 1, ..Default::default() }), cx);
		})
		.unwrap();
		for _ in 0..10 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		}
		let held = key_edges(&mut cx, window, "key-press-held");
		let (left_in, right_in) = (held.0 as i64 - rest.0 as i64, rest.1 as i64 - held.1 as i64);
		assert!(left_in >= 1 && right_in >= 1 && (left_in - right_in).abs() <= 1, "rest {rest:?}, held {held:?}");
		let still = cx.update_window(window, |_, window, _| window.find(ctl("probe", "wide")).bounds()).unwrap();
		assert_eq!(laid, still, "a press changes nothing in the layout");
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn long_words_in_a_key_are_cut_inside_its_room() {
		use gpui_kit::test::TestWindowExt as _;
		let (mut cx, window) = wide_key("Words far too long to fit inside one key of two hundred points");
		let (key, words) = cx
			.update_window(window, |_, window, _| (window.find(ctl("probe", "wide")).bounds(), window.find(ElementId::Name("cut:probe:wide-words".into())).bounds()))
			.unwrap();
		assert!(words.right() <= key.right() - px(16.) + px(0.5), "key {key:?}, words {words:?}");
	}
}
