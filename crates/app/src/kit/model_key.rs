//! Shared upward Model and Effort picker key (`Anchor::BottomRight`) used in Study and Lesson
//! writing rows. Reuses `derive/models` and `derive/effort` and builds menu items lazily so closed
//! keys allocate nothing per frame.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, SharedString, Window, div, px};
use gs_services::app::agent_models::Model;

use crate::derive::effort::effort_choices;
use crate::derive::models::{model_choices, shown_model};
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;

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

/// Upward Model and Effort trigger + menu (`ctl:<page>:model`), or None when no models are loaded.
/// Shrinks cleanly with an ellipsis when the writing row is tight while keeping the chevron whole.
pub(crate) fn model_key(spec: ModelKeySpec<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if spec.models.is_empty() {
		return None;
	}
	let page = spec.page;
	let menu_id = SharedString::from(format!("{page}-model"));
	let menu_open = popup::is_shown(&menu_id, cx);
	let label = shown_model(spec.models, spec.current_model).unwrap_or_else(|| "Model".into());
	let tokens = &cx.look().tokens;
	let words = Words::new(label, Role::Key, tokens.text.two).named(page, "model").cut();
	let words = if menu_open { words.no_tip() } else { words };
	let trigger = Key::new(ctl(page, "model"), KeyKind::Flat)
		.h(tokens.size.key)
		.px(px(10.))
		.gap(px(4.))
		.max_w_full()
		.min_w(px(56.))
		.flex_shrink(1.)
		.child(div().min_w_0().flex_shrink(1.).flex().child(words))
		.child(div().flex_none().child(PixelIcon::new(PixelGlyph::Chevron).rotate(270).color(tokens.text.three)));

	let pop = if !menu_open {
		menu::menu_lazy(menu_id, trigger, Anchor::BottomRight, Vec::new, window, cx)
	} else {
		let (choices, picked_model) = model_choices(spec.models, spec.current_model);
		let (efforts, picked_effort) = Model::find(spec.models, spec.current_model).map_or((Vec::new(), 0), |row| effort_choices(row, spec.current_effort));
		let first_effort = choices.len();
		let has_efforts = !efforts.is_empty();
		let on_pick_model = spec.on_pick_model;
		let on_pick_effort = spec.on_pick_effort;
		let build_items = move || {
			choices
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
				.chain(efforts.into_iter().enumerate().map(|(at, choice)| {
					let on_pick = on_pick_effort.clone();
					let level = choice.level.map(SharedString::from);
					MenuItem {
						id: SharedString::from(format!("{page}-effort-{at}")),
						square: None,
						end: (at == picked_effort).then_some(MenuEnd::Picked),
						label: choice.label.into(),
						danger: false,
						on_pick: Rc::new(move |window, cx| on_pick(level.clone(), window, cx)),
					}
				}))
				.collect()
		};
		if has_efforts {
			menu::menu_headed_lazy(menu_id, trigger, Anchor::BottomRight, build_items, (first_effort, "Effort".into()), window, cx)
		} else {
			menu::menu_lazy(menu_id, trigger, Anchor::BottomRight, build_items, window, cx)
		}
	};
	Some(div().min_w(px(56.)).flex_shrink(1.).child(pop).into_any_element())
}
