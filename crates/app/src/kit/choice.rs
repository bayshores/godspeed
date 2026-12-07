//! Choices: a binary notched switch with On/Off state text, a borderless notched segmented well
//! with high-contrast sliding fill, and a select list whose menu runs through `kit::menu`.

use std::rc::Rc;

use gpui_kit::base::{Selectable, Switch, SwitchTrack};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ClickEvent, ElementId, KeyDownEvent, MouseButton, Role as A11yRole, SharedString, TestSupportExt as _, Toggled, Window, div, px};

use super::keys::{Key, KeyKind};
use super::menu::{self, MenuEnd, MenuItem};
use super::pixel;
use super::pixel_icon::{PixelGlyph, PixelIcon};
use super::words::{Role, Words};
use super::{ctl, focus};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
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

/// A binary switch: "On"/"Off" text beside a 44×24 px notched track (hollow 2 px inset `--lh-edge`
/// off-state brightening on hover → solid `--foreground` on-state) with an 18×18 px notched knob
/// sliding `3 px ↔ 23 px` over 160 ms, inside a >= 28 px hit target.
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
	let hovered = window.use_keyed_state(ElementId::Name(format!("switch-hover:{page}:{thing}").into()), cx, |_, _| false);
	let is_hover = *hovered.read(cx);
	let (width, height, off, on, knob_size, knob_off, knob_on, slide, hover_edge, word_color, radius) = {
		let tokens = &cx.look().tokens;
		let look = &tokens.switch;
		(look.width, look.height, look.off, look.on, look.knob, look.knob_off, look.knob_on, look.slide, tokens.text.three, tokens.text.one, tokens.radius.key)
	};
	let inset = px(3.);
	let travel_on = width - inset - knob_size;
	let (on_t, edge_color, knob_x, knob_bg) = window.with_element_namespace(id.clone(), |window| {
		let on_t = motion::to("on", if checked { 1. } else { 0. }, slide, Travel::Tone, window, cx).clamp(0., 1.);
		let edge_color = motion::to("edge", if is_hover { hover_edge } else { off }, slide, Travel::Tone, window, cx);
		let knob_x = motion::to("knob-x", if checked { travel_on } else { inset }, slide, Travel::Place, window, cx);
		let knob_bg = motion::to("knob-bg", if checked { knob_on } else { knob_off }, slide, Travel::Tone, window, cx);
		(on_t, edge_color, knob_x, knob_bg)
	});
	let track_fill = on.opacity(on_t);
	let track_border = (on_t < 0.99).then_some(edge_color.opacity(1. - on_t));
	let ring = focus::ring(keys.is_focused(window) && window.last_input_was_keyboard(), &id, radius, window, cx);
	let knob = div().absolute().top(inset).left(knob_x).size(knob_size).child(pixel::notched_backdrop(knob_bg, None));
	let track = SwitchTrack::new(ElementId::Name(format!("switch-track:{page}:{thing}").into()))
		.checked(checked)
		.relative()
		.w(width)
		.h(height)
		.child(pixel::notched_backdrop(track_fill, track_border))
		.child(knob);
	let state_word = Words::new(if checked { "On" } else { "Off" }, Role::Key, word_color).named(page, &format!("{thing}-state"));
	Switch::new(id)
		.checked(checked)
		.accessibility_label(label)
		.track_focus(&keys)
		.relative()
		.min_h(px(28.))
		.flex()
		.items_center()
		.gap(px(8.))
		.flex_none()
		.cursor_pointer()
		.on_hover(move |over, _, cx| {
			hovered.update(cx, |slot, cx| {
				if *slot != *over {
					*slot = *over;
					cx.notify();
				}
			});
		})
		.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
		.on_change(move |next, _: &ClickEvent, window, cx| on_change(next, window, cx))
		.child(state_word)
		.child(track)
		.children(ring)
		.into_any_element()
}

/// A segmented choice nested inside a `.lh-sheet` (well uses `tokens.surface.well`), with a
/// high-contrast sliding `--lh-tint` fill (220 ms) and inverted `--background` ink on the pick.
pub(crate) fn segmented(
	id: &str,
	page: &'static str,
	options: Vec<ChoiceOption>,
	picked: usize,
	on_pick: OnPickIndex,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let fill = cx.look().tokens.choice.fill;
	segmented_with((id, page), options, picked, fill, on_pick, window, cx)
}

/// A segmented choice sitting directly on the bare page (well uses `tokens.surface.page_well`,
/// or a recessed page tint on Paper light where `page_well` equals `choice.picked`).
pub(crate) fn segmented_on_page(
	id: &str,
	page: &'static str,
	options: Vec<ChoiceOption>,
	picked: usize,
	on_pick: OnPickIndex,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fill = if tokens.is_light {
		tokens.surface.page.blend(tokens.text.one.opacity(0.10))
	} else {
		tokens.surface.page_well
	};
	segmented_with((id, page), options, picked, fill, on_pick, window, cx)
}

fn segmented_with(
	(id, page): (&str, &'static str),
	options: Vec<ChoiceOption>,
	picked: usize,
	fill: gpui_kit::Hsla,
	on_pick: OnPickIndex,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (height, picked_tone, gap) = {
		let look = &cx.look().tokens.choice;
		(look.height, look.picked, look.gap)
	};
	let count = options.len();
	let active = picked.min(count.saturating_sub(1));
	let handles: Vec<gpui_kit::FocusHandle> = options
		.iter()
		.enumerate()
		.map(|(index, opt)| focus::handle(&ctl(page, &opt.id), window, cx).tab_stop(index == active))
		.collect();
	let inner_h = (height - gap * 2.).max(px(28.));
	let items: Vec<AnyElement> = options
		.into_iter()
		.enumerate()
		.map(|(index, opt)| {
			let is_picked = index == active;
			let tokens = &cx.look().tokens;
			let color = if is_picked { tokens.text.one } else { tokens.text.two };
			let on_pick = on_pick.clone();
			Key::new(ctl(page, &opt.id), KeyKind::Flat)
				.role(A11yRole::RadioButton)
				.aria_label(opt.label.clone())
				.aria_toggled(if is_picked { Toggled::True } else { Toggled::False })
				.with_focus(handles[index].clone())
				.slid(is_picked)
				.h(inner_h)
				.px(px(14.))
				.corner(px(0.))
				.child(Words::new(opt.label, Role::Key, color).named(page, &opt.id))
				.on_click(move |_, window, cx| on_pick(index, window, cx))
				.into_any_element()
		})
		.collect();
	let list = h_flex().gap(gap).items_center().children(items);
	let body = sliding(id, list, (count > 0).then_some(active), picked_tone, window, cx);
	div()
		.id(ElementId::Name(format!("choice:{id}").into()))
		.role(A11yRole::RadioGroup)
		.relative()
		.p(gap)
		.flex()
		.flex_none()
		.items_center()
		.child(pixel::notched_backdrop(fill, None))
		.on_key_down(arrow_picks(handles, active, (&["left"], &["right"]), on_pick))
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
		let (height, fill_open, radius, ring_color, move_hover) = {
			let look = cx.look();
			(look.tokens.select.height, look.tokens.select.open, look.tokens.select.radius, look.tokens.ring.color, look.moves.hover.enter)
		};
		let fill = window.with_element_namespace(self.id.clone(), |window| motion::to("fill", if self.open { fill_open } else { self.fill_rest }, move_hover, Travel::Tone, window, cx));
		let tokens = &cx.look().tokens;
		let body = div()
			.id(self.id.clone())
			.role(A11yRole::ComboBox)
			.aria_label(self.label.clone())
			.aria_expanded(self.open)
			.relative()
			.w_full()
			.h(height)
			.px(px(12.))
			.gap(px(8.))
			.flex()
			.items_center()
			.justify_between()
			.cursor_pointer()
			.child(pixel::notched_backdrop(fill, self.open.then_some(ring_color)))
			.child(div().flex_1().min_w_0().flex().child(Words::new(self.label, Role::Ui, tokens.text.one).named(self.page, &self.thing).cut()))
			.child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.three))
			.test_support();
		focus::take(body, &self.id, radius, window, cx)
	}
}

/// What `select` needs to draw a Quiet select list trigger and menu.
pub(crate) struct SelectSpec {
	pub(crate) id: SharedString,
	pub(crate) page: &'static str,
	pub(crate) thing: SharedString,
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
	let trigger = SelectTrigger { id: ctl(spec.page, &spec.thing), page: spec.page, thing: spec.thing, label, fill_rest, open: false };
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
