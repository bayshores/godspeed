//! The model key in a page's writing row, for the start page and a lesson. It opens the model card
//! (`model_card.rs`) below it, or above it near the window's foot. The card is built only while it
//! shows, so a closed key costs nothing per frame.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, KeyDownEvent, SharedString, Window, div, px};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_services::app::agent_models::Model;

use crate::derive::effort::effort_choices;
use crate::derive::models::{model_choices, shown_model};
use crate::derive::settings_agent::agent_short_label;
use crate::kit::agent_card::AgentSetupState;
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::menu::{self, MenuCursor, RowHost};
use crate::kit::model_card::{self, Card, CardSpec, View};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup::{self, HostSpec, OnKey, Surface};
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::records::agent_models::{AgentModels, ModelList};
use crate::records::feed::Feed;

/// Callback when the learner picks a model or effort (None means Default).
pub(crate) type OnPick = Rc<dyn Fn(Option<SharedString>, &mut Window, &mut App)>;

/// Parameters for one page's model key.
pub(crate) struct ModelKeySpec<'a> {
	pub(crate) page: &'static str,
	pub(crate) agent_models: &'a AgentModels,
	pub(crate) current_model: Option<&'a str>,
	pub(crate) current_effort: Option<&'a str>,
	/// Where a failed list is asked for again.
	pub(crate) feed: &'a Entity<Feed>,
	/// What changes the agent.
	pub(crate) setup: &'a Entity<AgentSetupState>,
	pub(crate) on_pick_model: OnPick,
	pub(crate) on_pick_effort: OnPick,
}

/// The key (`ctl:<page>:model`) and its card, or None while the agent cannot run, when the page
/// shows its setup card instead. It gives way with an ellipsis in a tight row and keeps its chevron.
pub(crate) fn model_key(spec: ModelKeySpec<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page = spec.page;
	let menu_id = SharedString::from(format!("{page}-model"));
	let agent = spec.agent_models.agent?;
	if spec.agent_models.list == ModelList::Off {
		// The agent just picked cannot run: the card closes, and plays its leave.
		if !popup::is_shown(&menu_id, cx) {
			return None;
		}
		popup::close(&menu_id, window, cx);
	}
	let menu_open = popup::is_shown(&menu_id, cx);
	let label = match &spec.agent_models.list {
		ModelList::Ready(models) => shown_model(models, spec.current_model).unwrap_or_else(|| "Model".into()),
		ModelList::Off | ModelList::Loading | ModelList::Failed => agent_short_label(agent).into(),
	};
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

	let pop = if menu_open {
		open_card(menu_id, trigger, agent, spec, window, cx)
	} else {
		popup::host(host_spec(menu_id, None, cx), trigger, |_, _, _, _| div().into_any_element(), window, cx)
	};
	Some(div().min_w(px(56.)).flex_shrink(1.).child(pop).into_any_element())
}

/// The card picks its side for the least height it is of use at, since its list gives way.
fn host_spec(id: SharedString, on_key: Option<OnKey>, cx: &App) -> HostSpec {
	HostSpec { id, anchor: Anchor::TopRight, hang: false, on_release: false, on_open: None, on_key, need: Some(model_card::least(cx)) }
}

fn open_card(menu_id: SharedString, trigger: Key, agent: FolderAgent, spec: ModelKeySpec<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
	let view = View::new(agent, spec.agent_models.list.clone(), spec.current_model, spec.current_effort);
	let card = window.use_keyed_state(SharedString::from(format!("model-card:{}", spec.page)), cx, |_, cx| Card::new(view.clone(), 0, cx));
	let cursor = window.use_keyed_state(menu::cursor_key(&menu_id), cx, |_, _| MenuCursor::default());
	// The choices always start with Default, which is not drawn while there is no list.
	let rows: Vec<Option<SharedString>> = match &view.list {
		ModelList::Ready(models) => model_choices(models, spec.current_model).0.into_iter().map(|choice| choice.model.map(SharedString::from)).collect(),
		ModelList::Off | ModelList::Loading | ModelList::Failed => Vec::new(),
	};
	menu::follow_rows(&menu_id, &cursor, rows.iter().map(|model| model.clone().unwrap_or_default()).collect(), window, cx);
	let parent = window.current_view();
	let on_key = keys_of(&spec, rows, &card, &cursor, parent);
	let name = format!("menu:{menu_id}");
	let ModelKeySpec { page, feed, setup, on_pick_model, on_pick_effort, .. } = spec;
	let (feed, setup) = (feed.clone(), setup.clone());
	popup::host(
		host_spec(menu_id, Some(on_key), cx),
		trigger,
		move |control, phase, window, cx| {
			if cursor.read(cx).open_gen != phase.open_gen {
				cursor.update(cx, |cursor, _| *cursor = MenuCursor { lit: None, keyed: false, open_gen: phase.open_gen });
			}
			let room = model_card::room_under_error(phase.room, &setup, window, cx);
			card.update(cx, |card, cx| card.follow(view, phase.open_gen, room, cx));
			let host = RowHost { cursor: &cursor, control: &control, parent, short: true };
			let drawn = CardSpec { page, name: &name, host: &host, feed: &feed, setup: &setup, agent, room, open_gen: phase.open_gen, on_pick_model, on_pick_effort };
			let body = model_card::draw(&drawn, &card, window, cx);
			let menu = &cx.look().tokens.menu;
			let look = Surface { fill: menu.fill, size: popup::Size::even(menu.width, menu.padding), most: None, rows: None };
			popup::surface(&name, look, phase, false, body, window, cx)
		},
		window,
		cx,
	)
}

/// The card's own keys: up and down walk `rows`, the models drawn, Enter picks one, left and right
/// change Effort. With no rows it takes no key. A key inside the card that has the keyboard, such as
/// the switch, takes its own.
fn keys_of(spec: &ModelKeySpec<'_>, rows: Vec<Option<SharedString>>, card: &Entity<Card>, cursor: &Entity<MenuCursor>, parent: gpui_kit::EntityId) -> OnKey {
	let models = spec.agent_models.list.models();
	let (efforts, picked) = Model::find(models, spec.current_model).map_or((Vec::new(), 0), |model| effort_choices(model, spec.current_effort));
	let (on_pick_model, on_pick_effort) = (spec.on_pick_model.clone(), spec.on_pick_effort.clone());
	let (card, cursor) = (card.clone(), cursor.clone());
	Rc::new(move |event: &KeyDownEvent, control, window, cx| {
		if event.keystroke.modifiers.modified() || rows.is_empty() || !control.has_keys(window, cx) {
			return;
		}
		let key = event.keystroke.key.as_str();
		let lit = cursor.read(cx).lit;
		if let Some(next) = menu::walked(lit, key, rows.len()) {
			cursor.update(cx, |cursor, _| {
				cursor.lit = Some(next);
				cursor.keyed = true;
			});
			card.read(cx).view().show_lit(next, cx);
			cx.notify(parent);
		} else if matches!(key, "enter" | "space") {
			if let Some(model) = lit.and_then(|at| rows.get(at)) {
				control.close(window, cx);
				on_pick_model(model.clone(), window, cx);
			}
		} else if matches!(key, "left" | "right") && !efforts.is_empty() {
			let next = if key == "left" { picked.saturating_sub(1) } else { (picked + 1).min(efforts.len() - 1) };
			if next != picked {
				on_pick_effort(efforts[next].level.clone().map(SharedString::from), window, cx);
			}
		} else {
			return;
		}
		cx.stop_propagation();
		window.prevent_default();
	})
}
