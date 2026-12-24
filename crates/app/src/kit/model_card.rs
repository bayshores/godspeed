//! What the open model card holds: the switch between agents, the models of the agent in use, and
//! the Effort line of the model in use. Another agent's list slides in from its side of the switch
//! as the old one leaves, and the card's height glides to it. Only the list gives way in a short
//! room, so the switch and Effort stay in sight.

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};
use gs_core::spaces::agent_folder::FolderAgent;
use gs_services::app::agent_models::Model;

use crate::derive::effort::effort_choices;
use crate::derive::models::model_choices;
use crate::kit::agent_card::{AgentSetupState, AgentSwitcher, agent_switcher};
use crate::kit::changing::{changing_list, layers_now};
use crate::kit::menu::{self, MenuEnd, MenuItem, RowHost};
use crate::kit::model_key::OnPick;
use crate::kit::scroll_edges::{clear_of_fades, under_panel_fades};
use crate::kit::slider::{self, DiscreteSliderSpec};
use crate::kit::words::{Role, Words, width_of};
use crate::kit::{glass, keys, marks, reg};
use crate::look::ActiveLook as _;
use crate::look::glass::Glass;
use crate::motion::glide::glide;
use crate::motion::scroll::place;
use crate::motion::seconds_since;
use crate::motion::words::{Pace, WordsChange};
use crate::records::agent_models::ModelList;
use crate::records::feed::Feed;

/// How many models show before the list scrolls, and how many stay in the shortest room.
const MOST_ROWS: f32 = 5.;
const LEAST_ROWS: f32 = 2.;
/// The most lines the words about a switch that was not saved take.
const ERROR_LINES: usize = 2;

/// One agent's list as the card shows it, with its own place in the scroll.
#[derive(Clone)]
pub(super) struct View {
	agent: FolderAgent,
	pub(super) list: ModelList,
	model: Option<SharedString>,
	effort: Option<SharedString>,
	scroll: ScrollHandle,
}

impl View {
	pub(super) fn new(agent: FolderAgent, list: ModelList, model: Option<&str>, effort: Option<&str>) -> View {
		let owned = |pick: Option<&str>| pick.map(|pick| SharedString::from(pick.to_owned()));
		View { agent, list, model: owned(model), effort: owned(effort), scroll: ScrollHandle::new() }
	}

	fn same_list(&self, other: &View) -> bool {
		self.agent == other.agent && std::mem::discriminant(&self.list) == std::mem::discriminant(&other.list)
	}

	fn has_effort(&self) -> bool {
		Model::find(self.list.models(), self.model.as_deref()).is_some_and(|model| !model.efforts.is_empty())
	}

	/// Puts row `at` in sight in a list `height` tall.
	fn show_row(&self, at: usize, height: Pixels, cx: &App) {
		let row = cx.look().tokens.menu.short_row;
		let top = row * at as f32;
		if let Some(y) = clear_of_fades((top, top + row), -self.scroll.offset().y, height) {
			place(&self.scroll, y);
		}
	}

	/// Puts row `at`, lit by the keys, in sight in the list as it is drawn.
	pub(super) fn show_lit(&self, at: usize, cx: &App) {
		self.show_row(at, self.scroll.bounds().size.height, cx);
	}
}

/// The list the open card shows, and those on their way out.
pub(super) struct Card {
	change: WordsChange<View>,
	/// Where the change's clock starts.
	epoch: Instant,
	open_gen: u64,
}

impl Card {
	pub(super) fn new(view: View, open_gen: u64, cx: &App) -> Card {
		Card { change: WordsChange::settled(view), epoch: cx.background_executor().now(), open_gen }
	}

	/// Takes `view`, what there is to show now, in the opening `open_gen`: a list that opens or comes
	/// in starts with its picked row in sight. With no list to show, the card is closing and keeps the
	/// one it had.
	pub(super) fn follow(&mut self, view: View, open_gen: u64, room: Option<Pixels>, cx: &App) {
		if self.open_gen == open_gen {
			if view.list == ModelList::Off {
				return;
			}
			let shown = self.change.words();
			if shown.same_list(&view) {
				let scroll = shown.scroll.clone();
				self.change.renew(View { scroll, ..view });
				return;
			}
		}
		let (choices, picked) = model_choices(view.list.models(), view.model.as_deref());
		if let Some(at) = picked {
			view.show_row(at, (cx.look().tokens.menu.short_row * choices.len() as f32).min(list_most(view.has_effort(), room, cx)), cx);
		}
		if self.open_gen != open_gen {
			*self = Card::new(view, open_gen, cx);
			return;
		}
		let place = |agent: FolderAgent| FolderAgent::ALL.iter().position(|one| *one == agent);
		let way = match place(view.agent).cmp(&place(self.change.words().agent)) {
			std::cmp::Ordering::Less => -1.,
			std::cmp::Ordering::Equal => 0.,
			std::cmp::Ordering::Greater => 1.,
		};
		let (now, coming) = (seconds_since(self.epoch, cx), view.clone());
		self.change.go(view, way, (cx.reduce_motion(), Pace::Zen), now, |left| left.same_list(&coming));
	}

	pub(super) fn view(&self) -> &View {
		self.change.words()
	}
}

/// The card's height without its rows, with the Effort line or not.
fn around(effort: bool, cx: &App) -> Pixels {
	let tokens = &cx.look().tokens;
	let pad = tokens.menu.padding;
	pad * 3. + tokens.size.key + tokens.choice.gap * 2. + if effort { pad + tokens.size.key } else { px(0.) }
}

/// The shortest the card is still of use at: the switch, two models and Effort.
pub(super) fn least(cx: &App) -> Pixels {
	around(true, cx) + cx.look().tokens.menu.short_row * LEAST_ROWS
}

/// The most height the list takes with `room` for the whole card: a row at least.
fn list_most(effort: bool, room: Option<Pixels>, cx: &App) -> Pixels {
	let row = cx.look().tokens.menu.short_row;
	let most = row * MOST_ROWS;
	room.map_or(most, |room| most.min(room - around(effort, cx))).max(row)
}

/// What `room` leaves the card once it says why a switch was not saved.
pub(super) fn room_under_error(room: Option<Pixels>, setup: &Entity<AgentSetupState>, window: &Window, cx: &App) -> Option<Pixels> {
	let Some(why) = &setup.read(cx).error else { return room };
	let tokens = &cx.look().tokens;
	let wide = tokens.menu.width - (tokens.menu.padding + tokens.menu.side) * 2.;
	let lines = if width_of(why, Role::Ui, window, cx) > wide { ERROR_LINES as f32 } else { 1. };
	room.map(|room| room - Role::Ui.of(tokens).line * lines - tokens.menu.padding)
}

/// What the card is drawn from.
pub(super) struct CardSpec<'a> {
	pub(super) page: &'static str,
	pub(super) name: &'a str,
	pub(super) host: &'a RowHost<'a>,
	pub(super) feed: &'a Entity<Feed>,
	pub(super) setup: &'a Entity<AgentSetupState>,
	pub(super) agent: FolderAgent,
	pub(super) room: Option<Pixels>,
	pub(super) open_gen: u64,
	pub(super) on_pick_model: OnPick,
	pub(super) on_pick_effort: OnPick,
}

pub(super) fn draw(spec: &CardSpec<'_>, card: &Entity<Card>, window: &mut Window, cx: &mut App) -> AnyElement {
	let gap = cx.look().tokens.menu.padding;
	let (busy, error) = {
		let setup = spec.setup.read(cx);
		(setup.busy, setup.error.clone())
	};
	let setup = spec.setup.clone();
	let switcher = agent_switcher(
		AgentSwitcher {
			segmented_id: &format!("{}-model-agent", spec.page),
			page: spec.page,
			id_prefix: "model-agent-",
			agent: spec.agent,
			busy,
			fill: true,
			on_pick: Rc::new(move |agent, _, cx| setup.update(cx, |setup, cx| setup.pick_agent(agent, cx))),
		},
		window,
		cx,
	);
	let error = error.map(|why| div().w_full().px(cx.look().tokens.menu.side).child(Words::new(why, Role::Ui, cx.look().tokens.error_ink()).named("menu", &format!("{}-agent-error", spec.page)).clamped(ERROR_LINES)));
	let lists = changing_list(layers_now(&card.read(cx).change, card.read(cx).epoch, cx), |view, tail, window, cx| layer(spec, view, tail, window, cx), window, cx);
	let lists = glide(&format!("{}:model-lists", spec.page), lists, window, cx);
	v_flex().w_full().gap(gap).child(switcher).children(error).child(lists).into_any_element()
}

/// The list as `view` has it. `tail` ends every name in a leaving one, so no name is drawn twice.
fn layer(spec: &CardSpec<'_>, view: &View, tail: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	match &view.list {
		ModelList::Ready(models) => ready(spec, view, models, tail, window, cx),
		ModelList::Off | ModelList::Loading => {
			let tokens = &cx.look().tokens;
			waiting(cx).id(reg(&format!("{}:models-loading{tail}", spec.page))).child(marks::spinner(tokens.text.two, px(18.))).test_support().into_any_element()
		}
		ModelList::Failed => {
			let words = Words::new("Couldn't get the models.", Role::Ui, cx.look().tokens.bar.ink).named("menu", &format!("{}-models-failed{tail}", spec.page));
			let feed = spec.feed.clone();
			let retry = keys::plain(spec.page, &format!("models-retry{tail}"), "Try again", cx).on_click(move |_, _, cx| feed.update(cx, Feed::reload_agent_models));
			waiting(cx).gap(px(10.)).py(px(8.)).child(words).child(retry).into_any_element()
		}
	}
}

/// The room of a list that has no rows to show, what it holds in its middle.
fn waiting(cx: &App) -> gpui_kit::Div {
	v_flex().w_full().min_h(cx.look().tokens.menu.short_row * 3.).items_center().justify_center()
}

fn ready(spec: &CardSpec<'_>, view: &View, models: &[Model], tail: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = spec.page;
	let (choices, picked) = model_choices(models, view.model.as_deref());
	let items = choices
		.into_iter()
		.enumerate()
		.map(|(at, choice)| {
			let on_pick = spec.on_pick_model.clone();
			let next = choice.model.map(SharedString::from);
			MenuItem {
				id: SharedString::from(format!("{page}-model-{at}{tail}")),
				square: None,
				end: (picked == Some(at)).then_some(MenuEnd::Picked),
				label: choice.label.into(),
				danger: false,
				on_pick: Rc::new(move |window, cx| on_pick(next.clone(), window, cx)),
			}
		})
		.collect();
	let rows = menu::render_rows(&format!("{}{tail}", spec.name), spec.host, items, window, cx);
	let list = div()
		.id(reg(&format!("scroll:{page}:model-list{tail}")))
		.w_full()
		.max_h(list_most(view.has_effort(), spec.room, cx))
		.overflow_y_scroll()
		.track_scroll(&view.scroll)
		.child(rows)
		.test_support();
	let effort = view.has_effort().then(|| effort_line(spec, view, tail, window, cx));
	v_flex().w_full().gap(cx.look().tokens.menu.padding).child(under_panel_fades(list, &view.scroll)).children(effort).into_any_element()
}

/// Effort on one line at the card's foot, in a dark well: the word, the slider, and the level in use,
/// in the room of its longest level so the slider holds still as the level changes.
fn effort_line(spec: &CardSpec<'_>, view: &View, tail: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = spec.page;
	let (choices, picked) = Model::find(view.list.models(), view.model.as_deref()).map_or((Vec::new(), 0), |model| effort_choices(model, view.effort.as_deref()));
	let (well, muted, ink, edge, side) = {
		let tokens = &cx.look().tokens;
		(Glass { radius: tokens.radius.row, ..tokens.glass.well }, tokens.bar.muted, tokens.bar.ink, tokens.bar.edge, tokens.menu.side)
	};
	// The line has no room for the level a default stands for: it is read aloud with the slider.
	let shown: Vec<SharedString> = choices.iter().map(|choice| if choice.level.is_some() { choice.label.clone().into() } else { "Default".into() }).collect();
	let widest = shown.iter().map(|label| width_of(label, Role::Key, window, cx)).fold(px(0.), Pixels::max).ceil();
	let levels: Vec<Option<SharedString>> = choices.iter().map(|choice| choice.level.clone().map(SharedString::from)).collect();
	let on_pick = spec.on_pick_effort.clone();
	let track = slider::discrete_slider(
		DiscreteSliderSpec {
			id: SharedString::from(format!("{page}-effort{tail}")),
			region: SharedString::from(format!("{page}:effort-slider{tail}")),
			cell_page: "menu",
			cell_prefix: SharedString::from(format!("{page}-effort{tail}")),
			label: "Effort".into(),
			value_text: choices.get(picked).map(|choice| choice.label.clone().into()).unwrap_or_default(),
			count: levels.len(),
			active_idx: picked,
			filled: ink,
			empty: edge,
			ticks: slider::Ticks::Every,
			focusable: false,
			reset_gen: spec.open_gen,
			on_pick: Rc::new(move |at, window, cx| {
				if let Some(level) = levels.get(at) {
					on_pick(level.clone(), window, cx);
				}
			}),
			on_slide: None,
		},
		window,
		cx,
	);
	let value = Words::new(shown.get(picked).cloned().unwrap_or_default(), Role::Key, ink).named("menu", &format!("{page}-effort-value{tail}"));
	let line = h_flex()
		.relative()
		.w_full()
		.items_center()
		.gap(px(10.))
		.child(div().flex_none().child(Words::new("Effort", Role::Key, muted).named("menu", &format!("{page}-effort-heading{tail}"))))
		.child(div().flex_1().min_w_0().child(track))
		.child(h_flex().flex_none().w(widest).justify_end().child(value));
	div().id(reg(&format!("{page}:effort-well{tail}"))).relative().w_full().px(side).child(glass::backdrop(well)).child(line).test_support().into_any_element()
}
