//! Choices: a binary switch, a segmented choice with a sliding fill, and a select list whose menu
//! runs through `kit::menu`. Zero outlines anywhere; keyboard focus rings appear only after Tab.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{Selectable, Switch, SwitchTrack};
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, ClickEvent, ElementId, KeyDownEvent, MouseButton, SharedString, TestSupportExt as _, Window, div, px};

use super::keys::{Key, KeyKind};
use super::menu::{self, MenuItem, MenuLead};
use super::words::{Role, Words};
use super::{ctl, focus};
use crate::look::ActiveLook as _;
use crate::motion::fill::sliding;
use crate::motion::{self, Travel};

/// Callback invoked when a switch toggles to a new state.
#[cfg_attr(not(test), expect(dead_code, reason = "used by pages with switches and layout_check::screens_fields"))]
pub(crate) type OnToggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;
/// Callback invoked when a segmented choice or select picks option index `usize`.
#[cfg_attr(not(test), expect(dead_code, reason = "used by pages with choices/selects and layout_check::screens_fields"))]
pub(crate) type OnPickIndex = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// One option in a segmented choice or select list.
#[cfg_attr(not(test), expect(dead_code, reason = "used by pages with choices/selects and layout_check::screens_fields"))]
pub(crate) struct ChoiceOption {
	/// Suffix for its control id (`ctl:<page>:<id>` or `ctl:menu:<id>`).
	pub(crate) id: SharedString,
	pub(crate) label: SharedString,
}

/// A binary switch built on `gpui_kit::base::{Switch, SwitchTrack}` and painted from
/// `tokens.switch` with no border. Space, Enter, and click toggle it; Tab shows Quiet's ring.
#[cfg_attr(not(test), expect(dead_code, reason = "called by Settings, Follow, and layout_check::screens_fields"))]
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
	let look = &cx.look().tokens.switch;
	let (width, height, off, on, knob_size, knob_off, knob_on, slide) = (look.width, look.height, look.off, look.on, look.knob, look.knob_off, look.knob_on, look.slide);
	let inset = (height - knob_size) / 2.;
	let radius = height / 2.;
	let (track_bg, knob_x, knob_bg) = window.with_element_namespace(id.clone(), |window| {
		let track_bg = motion::to("track", if checked { on } else { off }, slide, Travel::Tone, window, cx);
		let knob_x = motion::to("knob-x", if checked { width - inset - knob_size } else { inset }, slide, Travel::Place, window, cx);
		let knob_bg = motion::to("knob-bg", if checked { knob_on } else { knob_off }, slide, Travel::Tone, window, cx);
		(track_bg, knob_x, knob_bg)
	});
	let ring = focus::ring(keys.is_focused(window) && window.last_input_was_keyboard(), &id, radius, window, cx);
	let knob = div().absolute().top(inset).left(knob_x).size(knob_size).rounded(knob_size / 2.).bg(knob_bg);
	let track = SwitchTrack::new(ElementId::Name(format!("switch-track:{page}:{thing}").into()))
		.checked(checked)
		.relative()
		.w(width)
		.h(height)
		.rounded(radius)
		.bg(track_bg)
		.child(knob);
	Switch::new(id)
		.checked(checked)
		.accessibility_label(label)
		.track_focus(&keys)
		.relative()
		.flex()
		.items_center()
		.flex_none()
		.cursor_pointer()
		.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
		.on_change(move |next, _: &ClickEvent, window, cx| on_change(next, window, cx))
		.child(track)
		.children(ring)
		.into_any_element()
}

/// A segmented choice: flat option keys inside a `tokens.choice` well with `motion::fill::sliding`
/// gliding the picked fill behind the options. Supports Tab, Left/Right arrows, Enter, and Space.
#[cfg_attr(not(test), expect(dead_code, reason = "called by Settings and layout_check::screens_fields"))]
pub(crate) fn segmented(
	id: &str,
	page: &'static str,
	options: Vec<ChoiceOption>,
	picked: usize,
	on_pick: OnPickIndex,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let look = &tokens.choice;
	let (height, fill, picked_tone, radius, gap) = (look.height, look.fill, look.picked, look.radius, look.gap);
	let count = options.len();
	let active = picked.min(count.saturating_sub(1));
	let handles: Vec<gpui_kit::FocusHandle> = options.iter().map(|opt| focus::handle(&ctl(page, &opt.id), window, cx)).collect();
	let inner_h = (height - gap * 2.).max(px(20.));
	let items: Vec<AnyElement> = options
		.into_iter()
		.enumerate()
		.map(|(index, opt)| {
			let is_picked = index == active;
			let color = if is_picked { cx.look().tokens.text.one } else { cx.look().tokens.text.two };
			let on_pick = on_pick.clone();
			Key::new(ctl(page, &opt.id), KeyKind::Flat)
				.with_focus(handles[index].clone())
				.slid(is_picked)
				.h(inner_h)
				.px(px(10.))
				.corner((radius - gap).max(px(4.)))
				.child(Words::new(opt.label, Role::Key, color).named(page, &opt.id))
				.on_click(move |_, window, cx| on_pick(index, window, cx))
				.into_any_element()
		})
		.collect();
	let list = h_flex().gap(gap).items_center().children(items);
	let body = sliding(id, list, (count > 0).then_some(active), picked_tone, window, cx);
	let on_arrow = on_pick;
	div()
		.id(ElementId::Name(format!("choice:{id}").into()))
		.p(gap)
		.rounded(radius)
		.bg(fill)
		.flex()
		.flex_none()
		.items_center()
		.on_key_down(move |event: &KeyDownEvent, window, cx| {
			if count == 0 || event.keystroke.modifiers.modified() {
				return;
			}
			let current = handles.iter().position(|handle| handle.is_focused(window)).unwrap_or(active);
			let next = match event.keystroke.key.as_str() {
				"left" => (current + count - 1) % count,
				"right" => (current + 1) % count,
				_ => return,
			};
			cx.stop_propagation();
			window.prevent_default();
			if let Some(handle) = handles.get(next) {
				window.focus(handle, cx);
			}
			on_arrow(next, window, cx);
		})
		.child(body)
		.test_support()
		.into_any_element()
}

/// Select trigger implementing `Selectable` so `kit::menu::menu` marks it open while its list shows.
#[derive(IntoElement)]
struct SelectTrigger {
	id: ElementId,
	page: &'static str,
	thing: SharedString,
	label: SharedString,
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

impl RenderOnce for SelectTrigger {
	fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
		let tokens = &cx.look().tokens;
		let look = &tokens.select;
		let (height, fill_rest, fill_open, radius) = (look.height, look.fill, look.open, look.radius);
		let move_hover = cx.look().moves.hover.enter;
		let fill = window.with_element_namespace(self.id.clone(), |window| motion::to("fill", if self.open { fill_open } else { fill_rest }, move_hover, Travel::Tone, window, cx));
		let tokens = &cx.look().tokens;
		let body = div()
			.id(self.id.clone())
			.w_full()
			.h(height)
			.px(px(10.))
			.gap(px(8.))
			.flex()
			.items_center()
			.justify_between()
			.rounded(radius)
			.bg(fill)
			.cursor_pointer()
			.child(div().flex_1().min_w_0().flex().child(Words::new(self.label, Role::Ui, tokens.text.one).named(self.page, &self.thing).cut()))
			.child(Icon::new(IconName::ChevronDown).size(px(14.)).flex_none().text_color(tokens.text.three))
			.test_support();
		focus::take(body, &self.id, radius, window, cx)
	}
}

/// What `select` needs to draw a Quiet select list trigger and menu.
#[cfg_attr(not(test), expect(dead_code, reason = "called by Settings and layout_check::screens_fields"))]
pub(crate) struct SelectSpec {
	pub(crate) id: SharedString,
	pub(crate) page: &'static str,
	pub(crate) thing: SharedString,
	pub(crate) placeholder: SharedString,
	pub(crate) options: Vec<ChoiceOption>,
	pub(crate) picked: Option<usize>,
}

/// A select list: a `tokens.select` trigger opening its choices through `kit::menu::menu`
/// (reusing Quiet's menu motion, arrow keys, Enter, Esc, and focus return).
#[cfg_attr(not(test), expect(dead_code, reason = "called by Settings and layout_check::screens_fields"))]
pub(crate) fn select(spec: SelectSpec, on_pick: OnPickIndex, window: &mut Window, cx: &mut App) -> AnyElement {
	let label = spec.picked.and_then(|at| spec.options.get(at)).map(|opt| opt.label.clone()).unwrap_or(spec.placeholder);
	let trigger = SelectTrigger { id: ctl(spec.page, &spec.thing), page: spec.page, thing: spec.thing, label, open: false };
	let items: Vec<MenuItem> = spec
		.options
		.into_iter()
		.enumerate()
		.map(|(index, opt)| {
			let on_pick = on_pick.clone();
			MenuItem {
				id: opt.id,
				lead: if spec.picked == Some(index) { MenuLead::Icon(IconName::Check) } else { MenuLead::Blank },
				label: opt.label,
				hint: None,
				tip: None,
				danger: false,
				on_pick: Rc::new(move |window, cx| on_pick(index, window, cx)),
			}
		})
		.collect();
	menu::menu(spec.id, trigger, Anchor::TopLeft, items, window, cx)
}
