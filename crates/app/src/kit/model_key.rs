//! Shared Model and Effort picker (`Anchor::TopRight`, flipping above when near the window foot)
//! used in Study and Lesson writing rows. Opens as one floating pop-up in the panel's glass with a
//! capped scrollable model list on top and, when the active model supports reasoning effort, the
//! Effort slider in a dark well below. Builds popover items lazily so closed keys allocate nothing
//! per frame.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, KeyDownEvent, SharedString, TestSupportExt as _, Window, div, px};
use gs_services::app::agent_models::Model;

use crate::derive::effort::effort_choices;
use crate::derive::models::{model_choices, shown_model};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::menu::{self, MenuCursor, MenuEnd, MenuItem, RowHost};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup::{self, HostSpec, OnAction, OnKey, Surface};
use crate::kit::slider::{self, DiscreteSliderSpec};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, glass, reg};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;

/// How many of the model list's rows show inside the popover before it scrolls.
const MODEL_LIST_ROWS: f32 = 6.;

/// Callback when the learner picks a model or effort (None means Default).
pub(crate) type OnPick = Rc<dyn Fn(Option<SharedString>, &mut Window, &mut App)>;

/// Parameters for one shared Model and Effort picker key.
pub(crate) struct ModelKeySpec<'a> {
	pub(crate) page: &'static str,
	pub(crate) models: &'a [Model],
	pub(crate) current_model: Option<&'a str>,
	pub(crate) current_effort: Option<&'a str>,
	pub(crate) on_pick_model: OnPick,
	pub(crate) on_pick_effort: OnPick,
}

/// Model and Effort trigger + popover (`ctl:<page>:model`), opening below its trigger when room
/// exists and flipping upward near the window bottom, or None when no models are loaded. Shrinks
/// cleanly with an ellipsis when the writing row is tight while keeping the chevron whole.
pub(crate) fn model_key(spec: ModelKeySpec<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if spec.models.is_empty() {
		return None;
	}
	let page = spec.page;
	let menu_id = SharedString::from(format!("{page}-model"));
	let menu_open = popup::is_shown(&menu_id, cx);
	let label = shown_model(spec.models, spec.current_model).unwrap_or_else(|| "Model".into());
	let tokens = &cx.look().tokens;
	let words = Words::new(label, Role::Key, tokens.text.one).named(page, "model").cut();
	let words = if menu_open { words.no_tip() } else { words };
	let trigger = Key::new(ctl(page, "model"), KeyKind::Tile)
		.h(tokens.size.key)
		.px(px(12.))
		.gap(px(6.))
		.max_w_full()
		.min_w(px(56.))
		.flex_shrink(1.)
		.child(div().min_w_0().flex_shrink(1.).flex().child(words))
		.child(div().flex_none().child(PixelIcon::new(PixelGlyph::Chevron).rotate(90).color(tokens.text.two)));

	let pop = if !menu_open {
		popup::host(HostSpec { id: menu_id, anchor: Anchor::TopRight, hang: false, on_release: false, on_open: None, on_key: None, tallest: None }, trigger, |_, _, _, _| div().into_any_element(), window, cx)
	} else {
		open_popover(page, menu_id, trigger, spec, window, cx)
	};
	Some(div().min_w(px(56.)).flex_shrink(1.).child(pop).into_any_element())
}

fn open_popover(page: &'static str, menu_id: SharedString, trigger: Key, spec: ModelKeySpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (choices, picked_model) = model_choices(spec.models, spec.current_model);
	let (efforts, picked_effort) = Model::find(spec.models, spec.current_model).map_or((Vec::new(), 0), |row| effort_choices(row, spec.current_effort));
	let on_pick_model = spec.on_pick_model;
	let on_pick_effort = spec.on_pick_effort;
	let model_ids = choices.iter().map(|choice| choice.model.clone().map(SharedString::from).unwrap_or_default()).collect();

	let items: Vec<MenuItem> = choices
		.into_iter()
		.enumerate()
		.map(|(at, choice)| {
			let on_pick = on_pick_model.clone();
			let next = choice.model.map(SharedString::from);
			MenuItem {
				id: SharedString::from(format!("{page}-model-{at}")),
				square: None,
				end: (picked_model == Some(at)).then_some(MenuEnd::Picked),
				label: choice.label.into(),
				danger: false,
				on_pick: Rc::new(move |window, cx| on_pick(next.clone(), window, cx)),
			}
		})
		.collect();

	let model_count = items.len();
	let model_actions: Vec<OnAction> = items.iter().map(|item| item.on_pick.clone()).collect();
	let effort_levels: Vec<Option<SharedString>> = efforts.iter().map(|choice| choice.level.clone().map(SharedString::from)).collect();
	let active_effort_label = efforts.get(picked_effort).map(|choice| SharedString::from(choice.label.clone()));

	let cursor = window.use_keyed_state(menu::cursor_key(&menu_id), cx, |_, _| MenuCursor::default());
	menu::follow_rows(&menu_id, &cursor, model_ids, window, cx);
	let parent = window.current_view();
	let on_key: OnKey = Rc::new({
		let cursor = cursor.clone();
		let key_efforts = effort_levels.clone();
		let on_key_effort = on_pick_effort.clone();
		move |event: &KeyDownEvent, control, window, cx| {
			if event.keystroke.modifiers.modified() {
				return;
			}
			let key = event.keystroke.key.as_str();
			if model_count > 0
				&& let Some(next) = menu::walked(cursor.read(cx).lit, key, model_count)
			{
				cx.stop_propagation();
				window.prevent_default();
				cursor.update(cx, |cursor, _| {
					cursor.lit = Some(next);
					cursor.keyed = true;
				});
				cx.notify(parent);
			} else if matches!(key, "enter" | "space") && model_count > 0 {
				cx.stop_propagation();
				window.prevent_default();
				if let Some(action) = cursor.read(cx).lit.and_then(|at| model_actions.get(at)) {
					control.close(window, cx);
					action(window, cx);
				}
			} else if matches!(key, "left" | "right") && !key_efforts.is_empty() {
				cx.stop_propagation();
				window.prevent_default();
				let next = if key == "left" { picked_effort.saturating_sub(1) } else { (picked_effort + 1).min(key_efforts.len() - 1) };
				if next != picked_effort {
					on_key_effort(key_efforts[next].clone(), window, cx);
				}
			}
		}
	});

	let name = format!("menu:{menu_id}");
	popup::host(
		HostSpec { id: menu_id, anchor: Anchor::TopRight, hang: false, on_release: false, on_open: None, on_key: Some(on_key), tallest: None },
		trigger,
		move |control, phase, window, cx| {
			if cursor.read(cx).open_gen != phase.open_gen {
				cursor.update(cx, |cursor, _| *cursor = MenuCursor { lit: None, keyed: false, open_gen: phase.open_gen });
			}
			let host = RowHost { cursor: &cursor, control: &control, parent };
			let rows = menu::render_rows(&name, &host, items, window, cx);
			let model_list = v_flex().id(reg(&format!("scroll:{page}:model-list"))).w_full().max_h(cx.look().tokens.menu.row * MODEL_LIST_ROWS).overflow_y_scroll().child(rows).test_support();
			let effort_well = active_effort_label.map(|active_label| {
				effort_section(EffortSection { page, active_label, levels: effort_levels, picked: picked_effort, open_gen: phase.open_gen, on_pick: on_pick_effort }, window, cx)
			});
			let (look, section_gap) = {
				let m = &cx.look().tokens.menu;
				(Surface { fill: m.fill, size: popup::Size::even(m.width, m.padding), most: None }, m.padding)
			};
			let body = v_flex().w_full().gap(section_gap).child(model_list).children(effort_well).into_any_element();
			popup::surface(&name, look, phase, false, body, window, cx)
		},
		window,
		cx,
	)
}

struct EffortSection {
	page: &'static str,
	active_label: SharedString,
	levels: Vec<Option<SharedString>>,
	picked: usize,
	open_gen: u64,
	on_pick: OnPick,
}

/// The Effort box at the foot of the menu: a dark well holding the word and the level in use on one
/// line, and the slider under them.
fn effort_section(section: EffortSection, window: &mut Window, cx: &mut App) -> AnyElement {
	let (well, muted, ink, edge, side) = {
		let tokens = &cx.look().tokens;
		(Glass { radius: px(pixel::ROW_RADIUS), ..tokens.glass.well }, tokens.bar.muted, tokens.bar.ink, tokens.bar.edge, tokens.menu.side)
	};
	let EffortSection { page, active_label, levels, picked, open_gen, on_pick } = section;
	let count = levels.len();
	let header = h_flex()
		.w_full()
		.items_center()
		.justify_between()
		.gap(px(8.))
		.child(Words::new("Effort", Role::Key, muted).named("menu", &format!("{page}-effort-heading")))
		.child(Words::new(active_label.clone(), Role::Key, ink).named("menu", &format!("{page}-effort-value")));
	let track = slider::discrete_slider(
		DiscreteSliderSpec {
			id: SharedString::from(format!("{page}-effort")),
			region: SharedString::from(format!("{page}:effort-slider")),
			cell_page: "menu",
			cell_prefix: SharedString::from(format!("{page}-effort")),
			label: "Effort".into(),
			value_text: active_label,
			count,
			active_idx: picked,
			filled: ink,
			empty: edge,
			ticks: slider::Ticks::Every,
			focusable: false,
			reset_gen: open_gen,
			on_pick: Rc::new(move |idx, window, cx| {
				if let Some(level) = levels.get(idx) {
					on_pick(level.clone(), window, cx);
				}
			}),
			on_slide: None,
		},
		window,
		cx,
	);
	div()
		.id(reg(&format!("{page}:effort-well")))
		.relative()
		.w_full()
		.px(side)
		.pt(px(10.))
		// The slider is a key high, taller than its knob: less room under it leaves the knob as far from
		// the foot as the words are from the top.
		.pb(px(4.))
		.child(glass::backdrop(well))
		.child(v_flex().relative().w_full().gap(px(6.)).child(header).child(track))
		.test_support()
		.into_any_element()
}
