//! Choices: a binary notched switch with On/Off state text, a borderless notched segmented well
//! with high-contrast sliding fill, and a select list whose menu runs through `kit::menu`.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::{Selectable, Switch, SwitchTrack};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ClickEvent, ElementId, KeyDownEvent, MouseButton, Pixels, Role as A11yRole, SharedString, TestSupportExt as _, Toggled, Window, div, px};

use super::changing;
use super::glass::{Squeeze, scaled, squeezed_as};
use super::keys::{DISABLED, Key, KeyKind};
use super::menu::{self, MenuEnd, MenuItem};
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::press::{self, Hold};
use super::words::{Role, Words};
use super::{ctl, focus, says_open};
use crate::look::ActiveLook as _;
use crate::look::tint::mix;
use crate::motion::fill::sliding_pick_pressed;
use crate::motion::{self, Travel};

/// Callback invoked when a switch toggles to a new state.
pub(crate) type OnToggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;
/// Callback invoked when a segmented choice or select picks option index `usize`.
pub(crate) type OnPickIndex = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One option in a segmented choice or select list.
pub(crate) struct ChoiceOption {
	/// Suffix for its control id (`ctl:<page>:<id>` or `ctl:menu:<id>`).
	pub(crate) id: SharedString,
	pub(crate) label: SharedString,
}

/// The space on each side of the words of an option drawn side by side.
pub(crate) const OPTION_SIDE: Pixels = px(14.);

/// How far the track has turned on when the knob changes between its off and on colors, either way.
const KNOB_TURNS: f32 = 0.45;

/// A binary switch: "On"/"Off" text beside a 44×24 px notched track (hollow 2 px inset `--lh-edge`
/// off-state brightening on hover → solid `--foreground` on-state) with an 18×18 px notched knob
/// sliding `3 px ↔ 23 px` over 160 ms, inside a hit target a key high.
pub(crate) fn switch(
	page: &str,
	thing: &str,
	checked: bool,
	label: impl Into<SharedString>,
	on_change: OnToggle,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let id = ctl(page, thing);
	let keys = focus::handle(&id, window, cx);
	let hold = Hold::new(&id, window, cx);
	let is_hover = hold.over(cx);
	let (width, height, off, on, knob_size, knob_off, knob_on, slide, hover_edge, word_color, radius, key_h) = {
		let tokens = &cx.look().tokens;
		let look = &tokens.switch;
		(look.width, look.height, look.off, look.on, look.knob, look.knob_off, look.knob_on, look.slide, tokens.text.three, tokens.text.one, tokens.radius.key, tokens.size.key)
	};
	let held = hold.amount(window, cx);
	let inset = px(3.);
	let travel_on = width - inset - knob_size;
	let (on_t, edge_color, knob_x, knob_bg) = window.with_element_namespace(id.clone(), |window| {
		let on_t = motion::to("on", if checked { 1. } else { 0. }, slide, Travel::Tone, window, cx).clamp(0., 1.);
		let edge_color = motion::to("edge", if is_hover { hover_edge } else { off }, slide, Travel::Tone, window, cx);
		let knob_x = motion::to("knob-x", if checked { travel_on } else { inset }, slide, Travel::Place, window, cx);
		// The knob and the track cross in lightness as the track turns, so a knob that blended with it
		// would be its own color's for a frame or two. It turns in the one frame that the track passes
		// `KNOB_TURNS`, where light and dark knob alike stand clear of it.
		let knob_bg = if on_t < KNOB_TURNS { knob_off } else { knob_on };
		(on_t, edge_color, knob_x, knob_bg)
	});
	// Held, the hollow track takes the press's white and the solid one gives way toward the glass.
	let track_fill = mix(press::solid_step(on, held, cx).opacity(on_t), press::white(held, cx), 1. - on_t);
	let track_border = (on_t < 0.99).then_some(edge_color.opacity(1. - on_t));
	let ring = focus::ring(keys.is_focused(window) && window.last_input_was_keyboard(), &id, radius, window, cx);
	let knob = div().id(ElementId::Name(format!("switch-knob:{page}:{thing}").into())).absolute().top(inset).left(knob_x).size(knob_size).child(pixel::notched_backdrop(knob_bg, None)).test_support();
	let track = SwitchTrack::new(ElementId::Name(format!("switch-track:{page}:{thing}").into()))
		.checked(checked)
		.relative()
		.w(width)
		.h(height)
		.child(pixel::notched_backdrop(track_fill, track_border))
		.child(knob);
	// "On" and "Off" cross, so the words are never replaced in one frame.
	let state_word = changing::crossing(page, &format!("{thing}-state"), &checked, |checked, named| Some(named.words(Words::new(if *checked { "On" } else { "Off" }, Role::Key, word_color), &format!("{thing}-state"))), window, cx);
	let switch = Switch::new(id)
		.checked(checked)
		.accessibility_label(label)
		.track_focus(&keys)
		.relative()
		.min_h(key_h)
		.flex()
		.items_center()
		.flex_none()
		.cursor_pointer()
		.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
		.on_change(move |next, _: &ClickEvent, window, cx| on_change(next, window, cx))
		.child(scaled(h_flex().items_center().gap(px(8.)).child(state_word).child(track), press::scale(held, cx)))
		.children(ring);
	hold.wire(switch).into_any_element()
}

/// A segmented choice: a well in `tokens.choice.fill` whose picked option sits on a sliding key's
/// glass in `tokens.choice.picked`, the others lifting as rows under the pointer. Its keys are a key
/// high, and the well is their height and its gap above and below.
pub(crate) fn segmented(
	id: &str,
	page: &'static str,
	options: Vec<ChoiceOption>,
	picked: usize,
	on_pick: OnPickIndex,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	segmented_while(SegmentedSpec { id, page, options, picked, busy: false, fill: false }, on_pick, window, cx)
}

/// What `segmented_while` draws.
pub(crate) struct SegmentedSpec<'a> {
	pub(crate) id: &'a str,
	pub(crate) page: &'static str,
	pub(crate) options: Vec<ChoiceOption>,
	pub(crate) picked: usize,
	/// Something runs that a pick cannot go beside.
	pub(crate) busy: bool,
	/// Its keys share the width it is given, in place of taking their own.
	pub(crate) fill: bool,
}

/// A segmented choice that is off while its card is busy, dimmed as one with the keys beside it. It
/// stays on through the save of its own pick: off, its options let go of the keyboard, so the arrows
/// would stop after one step, and the whole choice would dim for a moment at each pick.
pub(crate) fn segmented_while(spec: SegmentedSpec<'_>, on_pick: OnPickIndex, window: &mut Window, cx: &mut App) -> AnyElement {
	let SegmentedSpec { id, page, options, picked, busy, fill: fills } = spec;
	let own_pick = window.use_keyed_state(ElementId::Name(format!("choice-own-pick:{id}").into()), cx, |_, _| false);
	if !busy {
		own_pick.update(cx, |own, _| *own = false);
	}
	let off = busy && !*own_pick.read(cx);
	let dim = window.with_element_namespace(ElementId::Name(format!("choice:{id}").into()), |window| motion::to("off", if off { DISABLED } else { 1. }, cx.look().moves.key, Travel::Tone, window, cx));
	let (fill, gap, inner_radius, unpicked_ink) = {
		let tokens = &cx.look().tokens;
		let look = &tokens.choice;
		let unpicked_ink = tokens.panel_ink(tokens.text.two, look.fill, gpui_kit::white().opacity(tokens.glass.push.hover));
		(look.fill, look.gap, tokens.radius.mark_key, unpicked_ink)
	};
	let count = options.len();
	let active = picked.min(count.saturating_sub(1));
	let on_pick: OnPickIndex = Rc::new(move |index, window, cx| {
		if index != active {
			own_pick.update(cx, |own, _| *own = true);
		}
		on_pick(index, window, cx);
	});
	let handles: Vec<gpui_kit::FocusHandle> = options
		.iter()
		.enumerate()
		.map(|(index, opt)| focus::handle(&ctl(page, &opt.id), window, cx).tab_stop(index == active))
		.collect();
	// The picked key's press squeezes its glass and the key as one, as the lit tab's does.
	let press = Rc::new(Cell::new(Squeeze::default()));
	let items: Vec<AnyElement> = options
		.into_iter()
		.enumerate()
		.map(|(index, opt)| {
			let is_picked = index == active;
			let color = if is_picked { cx.look().tokens.text.one } else { unpicked_ink };
			let on_pick = on_pick.clone();
			let key = Key::new(ctl(page, &opt.id), KeyKind::Row)
				.role(A11yRole::RadioButton)
				.aria_label(opt.label.clone())
				.aria_toggled(if is_picked { Toggled::True } else { Toggled::False })
				.with_focus(handles[index].clone())
				.slid(is_picked)
				// The choice dims as one, its glass and well with its words.
				.disabled(off)
				.dims(1.)
				.h(cx.look().tokens.size.key)
				.px(if fills { px(6.) } else { OPTION_SIDE })
				.when(fills, |key| key.flex_grow(1.).justify_center())
				.corner(inner_radius)
				.child(Words::new(opt.label, Role::Key, color).named(page, &opt.id))
				.on_click(move |_, window, cx| on_pick(index, window, cx));
			if is_picked { squeezed_as(key.squeezes(press.clone()), press.clone()).into_any_element() } else { key.into_any_element() }
		})
		.collect();
	let list = h_flex().gap(gap).items_center().children(items);
	let body = sliding_pick_pressed(id, list, (count > 0).then_some(active), inner_radius, Some(press), window, cx);
	div()
		.id(ElementId::Name(format!("choice:{id}").into()))
		.role(A11yRole::RadioGroup)
		.relative()
		.p(gap)
		.flex()
		.flex_none()
		.when(fills, |well| well.w_full().flex_col())
		.when(!fills, |well| well.items_center())
		.when(dim < 1., |well| well.opacity(dim))
		.child(pixel::notched_backdrop(fill, None))
		.when(!off, |well| well.on_key_down(arrow_picks(handles, active, (&["left"], &["right"]), on_pick)))
		.child(body)
		.test_support()
		.into_any_element()
}

/// The arrow keys of a pick-one group: a key in `back` or `ahead` moves the pick through `handles`,
/// wrapping round, and takes the keys with it.
pub(crate) fn arrow_picks(
	handles: Vec<gpui_kit::FocusHandle>,
	active: usize,
	(back, ahead): (&'static [&'static str], &'static [&'static str]),
	on_pick: OnPickIndex,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
	move |event, window, cx| {
		let count = handles.len();
		if count == 0 || event.keystroke.modifiers.modified() {
			return;
		}
		let current = handles.iter().position(|handle| handle.is_focused(window)).unwrap_or(active);
		let key = event.keystroke.key.as_str();
		let next = if back.contains(&key) {
			(current + count - 1) % count
		} else if ahead.contains(&key) {
			(current + 1) % count
		} else {
			return;
		};
		cx.stop_propagation();
		window.prevent_default();
		if let Some(handle) = handles.get(next) {
			window.focus(handle, cx);
		}
		on_pick(next, window, cx);
	}
}

/// Select trigger implementing `Selectable` so `kit::menu::menu` marks it open while its list shows.
#[derive(IntoElement)]
struct SelectTrigger {
	id: ElementId,
	page: &'static str,
	thing: SharedString,
	name: SharedString,
	label: SharedString,
	fill_rest: gpui_kit::Hsla,
	open: bool,
}

impl Selectable for SelectTrigger {
	fn selected(mut self, selected: bool) -> Self {
		self.open = selected;
		self
	}

	fn is_selected(&self) -> bool {
		self.open
	}
}

impl super::popup::Trigger for SelectTrigger {}

impl RenderOnce for SelectTrigger {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let hold = Hold::new(&self.id, window, cx);
		let over = hold.over(cx);
		let (height, fill_open, fill_hover, radius, ring_color, hover_mv) = {
			let look = cx.look();
			let t = &look.tokens;
			(t.select.height, t.select.open, t.menu.row_hover, t.select.radius, t.ring.color, look.moves.hover)
		};
		let target_fill = if self.open {
			fill_open
		} else if over {
			fill_hover
		} else {
			self.fill_rest
		};
		let mv = if self.open || over { hover_mv.enter } else { hover_mv.leave };
		let fill = window.with_element_namespace(self.id.clone(), |window| motion::to("fill", target_fill, mv, Travel::Tone, window, cx));
		let held = hold.amount(window, cx);
		let fill = press::pressed_fill(fill, fill_hover, held, cx);
		let tokens = &cx.look().tokens;
		let inner = div()
			.relative()
			.size_full()
			.px(px(12.))
			.gap(px(8.))
			.flex()
			.items_center()
			.justify_between()
			.child(pixel::notched_backdrop(fill, self.open.then_some(ring_color)))
			.child(div().flex_1().min_w_0().flex().child(Words::new(self.label, Role::Ui, tokens.text.one).named(self.page, &self.thing).cut()))
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.three));
		let body = says_open(div().id(self.id.clone()), self.open)
			.role(A11yRole::ComboBox)
			.aria_label(self.name)
			.relative()
			.w_full()
			.h(height)
			.cursor_pointer()
			.child(scaled(inner, press::scale(held, cx)))
			.test_support();
		let body = hold.wire(body);
		focus::take(body, &self.id, radius, window, cx)
	}
}

/// What `select` needs to draw a Quiet select list trigger and menu.
pub(crate) struct SelectSpec {
	pub(crate) id: SharedString,
	pub(crate) page: &'static str,
	pub(crate) thing: SharedString,
	/// What is chosen in the list, which a screen reader says before the choice.
	pub(crate) name: SharedString,
	pub(crate) placeholder: SharedString,
	pub(crate) options: Vec<ChoiceOption>,
	pub(crate) picked: Option<usize>,
}

/// A select list nested inside a `.lh-sheet`, stepping down to `tokens.select.fill`.
pub(crate) fn select(spec: SelectSpec, on_pick: OnPickIndex, window: &mut Window, cx: &mut App) -> AnyElement {
	let fill = cx.look().tokens.select.fill;
	select_with(spec, fill, on_pick, window, cx)
}

/// A select list directly on the bare page, stepping up to `tokens.surface.page_well`.
pub(crate) fn select_on_page(spec: SelectSpec, on_pick: OnPickIndex, window: &mut Window, cx: &mut App) -> AnyElement {
	let fill = cx.look().tokens.surface.page_well;
	select_with(spec, fill, on_pick, window, cx)
}

fn select_with(spec: SelectSpec, fill_rest: gpui_kit::Hsla, on_pick: OnPickIndex, window: &mut Window, cx: &mut App) -> AnyElement {
	let label = spec.picked.and_then(|at| spec.options.get(at)).map(|opt| opt.label.clone()).unwrap_or(spec.placeholder);
	let trigger = SelectTrigger { id: ctl(spec.page, &spec.thing), page: spec.page, thing: spec.thing, name: spec.name, label, fill_rest, open: false };
	let items: Vec<MenuItem> = spec
		.options
		.into_iter()
		.enumerate()
		.map(|(index, opt)| {
			let on_pick = on_pick.clone();
			MenuItem {
				id: opt.id,
				square: None,
				end: (spec.picked == Some(index)).then_some(MenuEnd::Picked),
				label: opt.label,
				danger: false,
				on_pick: Rc::new(move |window, cx| on_pick(index, window, cx)),
			}
		})
		.collect();
	menu::menu(spec.id, trigger, Anchor::TopLeft, items, window, cx)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
	use gpui_kit::test::TestWindowExt as _;
	use gpui_kit::{AnyWindowHandle, Context, Entity, HeadlessAppContext, Render, size};

	use super::*;
	use crate::headless;

	/// A card whose own pick starts a save, as the agent switch's does.
	struct Card {
		picked: usize,
		busy: bool,
	}

	impl Render for Card {
		fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
			let options = ["one", "two", "three"].map(|name| ChoiceOption { id: name.into(), label: name.into() }).into();
			let card = cx.entity();
			let save = Rc::new(move |index, _: &mut Window, cx: &mut App| {
				card.update(cx, |card, cx| {
					(card.picked, card.busy) = (index, true);
					cx.notify();
				});
			});
			div().p(px(16.)).child(segmented_while(SegmentedSpec { id: "probe", page: "probe", options, picked: self.picked, busy: self.busy, fill: false }, save, window, cx))
		}
	}

	fn set_busy(cx: &mut HeadlessAppContext, window: AnyWindowHandle, card: &Entity<Card>, busy: bool) {
		cx.update(|cx| {
			card.update(cx, |card, cx| {
				card.busy = busy;
				cx.notify();
			});
		});
		draw(cx, window);
	}

	fn draw(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
	}

	/// Whether the option is off, and whether it has the keyboard.
	fn option(cx: &mut HeadlessAppContext, window: AnyWindowHandle, name: &str) -> (bool, bool) {
		cx.update_window(window, |_, window, _| {
			let key = window.find(ctl("probe", name));
			let off = key.disabled() == Some(true);
			(off, !off && key.focused() == Some(true))
		})
		.unwrap()
	}

	#[test]
	fn a_choice_keeps_the_keyboard_through_its_own_save_and_is_off_while_something_else_runs() {
		let mut cx = headless::context();
		let (window, card) = headless::open(&mut cx, size(px(400.), px(120.)), |_, cx| cx.new(|_| Card { picked: 0, busy: false }));
		draw(&mut cx, window);
		cx.update_window(window, |_, window, cx| window.focus_next(cx)).unwrap();
		draw(&mut cx, window);
		assert_eq!(option(&mut cx, window, "one"), (false, true), "Tab reaches the picked option");
		for (picked, name) in [(1, "two"), (2, "three")] {
			cx.update_window(window, |_, window, cx| window.press("right", cx)).unwrap();
			draw(&mut cx, window);
			assert_eq!(cx.update(|cx| (card.read(cx).picked, card.read(cx).busy)), (picked, true), "the arrow did not pick {name}");
			assert_eq!(option(&mut cx, window, name), (false, true), "{name} let go of the keyboard while its own pick was saved");
			set_busy(&mut cx, window, &card, false);
		}

		set_busy(&mut cx, window, &card, true);
		for name in ["one", "two", "three"] {
			assert!(option(&mut cx, window, name).0, "{name} is live while something else runs");
		}
		cx.update_window(window, |_, window, cx| window.click(ctl("probe", "one"), cx)).unwrap();
		assert_eq!(cx.update(|cx| card.read(cx).picked), 2, "an option that is off was picked");
		set_busy(&mut cx, window, &card, false);
		assert!(!option(&mut cx, window, "one").0, "the choice stays off after the work ended");
	}
}
