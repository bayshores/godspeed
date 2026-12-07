//! Quiet layout for the Knowledge Graph page (`SpacePage::Graph` and `Place::Graph`):
//! - Waiting / Failed + Retry / Empty (linking to Files tab in a space, or Add files on No space)
//! - Active: quiet top Find / Add files strip, full-room native GPUI Constellation Canvas with
//!   optional docked Topic or Fact slip below (or taking the room on small windows), pinned foot
//!   bar with topic/fact counts + All facts + Whole space, and full-bleed All-facts chain table.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, Window, div, px};

use crate::derive::graph::{CamFrame, nothing_grouped, panel_alone, sorts_next_line, top_zoom};
use crate::derive::graph_figures::{figures_of, rest_lines};
use crate::derive::graph_layout::{fit_picture, star_pitch};
use crate::frame::go_to;
use crate::kit::graph::PAGE;
use crate::kit::graph::bar::{FootInfo, foot_bar, import_errors};
use crate::kit::graph::canvas::constellation_canvas;
use crate::kit::graph::chain_table::chain_table_overlay;
use crate::kit::graph::panels::{fact_pane, topic_pane};
use crate::kit::graph::reveal::{PanelKey, constellation_reveal, slip_frame};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::glide::glide;
use crate::pages::graph::{CachedScene, GraphModel};
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::graph::{GraphData, GraphFactRecord};

/// Composes the Knowledge Graph page for `room`.
pub(crate) fn graph(model: &GraphModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let pad_x = cx.look().tokens.space.page_side.at(room.width);
	let root_id = reg_fills(&format!("{PAGE}:{}", room.width.name()), "graph fills the page area");

	match &model.data {
		Read::Waiting { .. } => {
			let tokens = &cx.look().tokens;
			v_flex()
				.id(root_id)
				.size_full()
				.items_center()
				.justify_center()
				.child(Words::new("Loading your graph…", Role::Body, tokens.text.two).named(PAGE, "loading"))
				.test_support()
				.into_any_element()
		}
		Read::Failed(why) => {
			let retry_page = model.page.clone();
			let retry = keys::plain(PAGE, "load-retry", "Try again", cx).on_click(move |_, _, cx| retry_page.update(cx, |g, cx| g.reload(cx)));
			let tokens = &cx.look().tokens;
			v_flex()
				.id(root_id)
				.size_full()
				.px(pad_x)
				.py(px(24.))
				.gap(px(12.))
				.child(Words::new("Couldn't load your graph.", Role::Body, tokens.status.wrong).named(PAGE, "load-failed").wraps())
				.child(Words::new(why.clone(), Role::Ui, tokens.text.two).named(PAGE, "load-failed-detail").wraps())
				.child(h_flex().child(retry))
				.test_support()
				.into_any_element()
		}
		Read::Ready(data) => ready_graph(model, data, room, pad_x, root_id, window, cx),
	}
}

fn ready_graph(
	model: &GraphModel,
	data: &GraphData,
	room: Room,
	pad_x: gpui_kit::Pixels,
	root_id: gpui_kit::ElementId,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if model.chains_open
		&& let Some(snap) = &data.snapshot
	{
		let narrow = room.size.width < px(900.);
		return div()
			.id(root_id)
			.size_full()
			.child(chain_table_overlay(model, snap, pad_x, narrow, window, cx))
			.test_support()
			.into_any_element();
	}

	let has_facts = !data.facts.is_empty();
	let top = import_errors(model, pad_x, cx);

	if data.topics.is_empty() || !has_facts {
		return v_flex()
			.id(root_id)
			.size_full()
			.children(top)
			.child(empty_graph(model, pad_x, window, cx))
			.test_support()
			.into_any_element();
	}

	let room_w = f32::from(room.size.width).max(320.);
	let room_h = f32::from(room.size.height).max(240.);
	let stacked = room_w < 760.;
	let selected_topic = model.selected_topic.as_deref().and_then(|id| data.topics.iter().find(|t| t.id.as_ref() == id));
	let selected_fact = model.selected_fact.as_deref().and_then(|id| data.facts.iter().find(|f| f.id.as_ref() == id));
	let has_panel = selected_fact.is_some() || selected_topic.is_some();
	let alone = has_panel && panel_alone(room_w, room_h);

	let top_h = if top.is_some() { 44. } else { 0. };
	let foot_h = 48.;
	let panel_est_h = if has_panel && !alone { (room_h * 0.36).clamp(180., 320.) } else { 0. };
	let measured = model.page.read(cx).last_canvas_bounds.get().size;
	let fallback_w = (room_w - f32::from(pad_x) * 2.).max(240.);
	let fallback_h = (room_h - top_h - foot_h - panel_est_h).max(160.);
	let (canvas_w, canvas_h) = if f32::from(measured.width) > 40. && f32::from(measured.height) > 40. && !alone {
		(f32::from(measured.width), f32::from(measured.height))
	} else {
		(fallback_w, fallback_h)
	};

	let base_scene = cached_scene(model, data, canvas_w, canvas_h, cx);
	let (cam, scene) = model.page.update(cx, |g, cx| g.current_cam(&base_scene, &data.topic_links, window, cx));
	let max_zoom = top_zoom(scene.nn, scene.frame);
	let in_view = if alone { None } else { model.page.read(cx).in_view(&scene.sky, scene.frame, cam, scene.nn, &scene.figures) };
	let reveal = constellation_reveal(model.scope.as_ref(), &scene.sky, window, cx);

	let note = (nothing_grouped(&data.topics) && !data.grouping).then(|| sorts_next_line(&model.teacher, data.facts.len(), data.min_facts_for_topics));

	let target_key = if let Some(fact) = selected_fact {
		Some(PanelKey::Fact { fact_id: fact.id.clone(), topic_id: selected_topic.map(|t| t.id.clone()) })
	} else {
		selected_topic.map(|t| PanelKey::Topic(t.id.clone()))
	};
	let slip_info = slip_frame(target_key, panel_est_h, window, cx);
	let moving_panel = build_moving_panel(model, data, &slip_info, (stacked, alone), window, cx);

	let body = if alone && !slip_info.closing {
		v_flex()
			.flex_1()
			.min_h_0()
			.w_full()
			.px(pad_x)
			.py(px(8.))
			.children(moving_panel)
			.into_any_element()
	} else {
		let picture = div()
			.flex_1()
			.min_h_0()
			.w_full()
			.px(pad_x)
			.child(constellation_canvas(model, data, scene, cam, (note, reveal), window, cx));
		let slip = moving_panel.map(|p| div().flex_none().w_full().px(pad_x).pt(px(8.)).child(p));
		v_flex().flex_1().min_h_0().w_full().child(picture).children(slip).into_any_element()
	};

	let topic_count = data.topics.iter().filter(|t| !t.ungrouped).count();
	let zoom = (!alone).then_some((cam, max_zoom));
	let foot = foot_bar(
		model,
		FootInfo { topic_count, fact_count: data.facts.len(), in_view: in_view.as_ref(), can_open_chains: data.snapshot.is_some(), zoom },
		pad_x,
		cx,
	);

	v_flex()
		.id(root_id)
		.size_full()
		.min_h_0()
		.children(top)
		.child(body)
		.child(foot)
		.test_support()
		.into_any_element()
}

fn cached_scene(model: &GraphModel, data: &GraphData, canvas_w: f32, canvas_h: f32, cx: &App) -> Rc<CachedScene> {
	let g = model.page.read(cx);
	let cache_key = (g.data_version, canvas_w.round() as u32, canvas_h.round() as u32);
	let mut cache = g.scene_cache.borrow_mut();
	if let Some((key, cached)) = cache.as_ref()
		&& *key == cache_key
	{
		return Rc::clone(cached);
	}
	let (sky, scale) = fit_picture(&data.topics, &data.topic_links, &data.facts, canvas_w, canvas_h);
	let nn = star_pitch(&sky);
	let chains = data.snapshot.as_ref().map_or(&[][..], |s| s.chains.as_slice());
	let figures = figures_of(&sky, chains, nn);
	let rest_edges = rest_lines(&sky, &data.topic_links);
	let facts: HashMap<String, GraphFactRecord> = data.facts.iter().map(|f| (f.id.to_string(), f.clone())).collect();
	let cam_frame = CamFrame { w: canvas_w, h: canvas_h, scale, sky_w: sky.width, sky_h: sky.height };
	let built = Rc::new(CachedScene { sky, frame: cam_frame, nn, figures, rest_edges, facts });
	*cache = Some((cache_key, Rc::clone(&built)));
	built
}

fn build_moving_panel(
	model: &GraphModel,
	data: &GraphData,
	slip_info: &crate::kit::graph::reveal::SlipFrame,
	(stacked, alone): (bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> Option<AnyElement> {
	let panel_el = slip_info.shown.as_ref().and_then(|key| match key {
		PanelKey::Fact { fact_id, topic_id } => {
			let fact = data.facts.iter().find(|f| &f.id == fact_id)?;
			let topic = topic_id.as_deref().and_then(|tid| data.topics.iter().find(|t| t.id.as_ref() == tid));
			Some(fact_pane(model, data, (fact, topic), (stacked, alone), (slip_info.motion, slip_info.started), window, cx))
		}
		PanelKey::Topic(topic_id) => {
			let topic = data.topics.iter().find(|t| &t.id == topic_id)?;
			Some(topic_pane(model, data, topic, (stacked, alone), (slip_info.motion, slip_info.started), window, cx))
		}
	})?;
	// Keep the slip inside `glide("graph-slip", ...)` while open so its height is already
	// measured before a `PanelMotion::Swap`, allowing swap transitions to glide smoothly.
	let inner = if !alone { glide("graph-slip", panel_el, window, cx) } else { panel_el };
	let body = div().w_full().relative().top(slip_info.offset_y).child(inner);
	let body = if slip_info.closing { crate::motion::inert(body) } else { body };
	Some(div().w_full().overflow_hidden().child(body).into_any_element())
}

fn empty_graph(model: &GraphModel, pad_x: gpui_kit::Pixels, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let action = if let Some(space_id) = &model.scope {
		let target = Place::Space { id: space_id.clone(), page: SpacePage::Progress };
		Key::new(ctl(PAGE, "empty-add-files"), KeyKind::Plain)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new("Add files", Role::Key, tokens.text.one).named(PAGE, "empty-add-files-label"))
			.on_click(go_to(&model.frame, target, window))
			.into_any_element()
	} else {
		let import_page = model.page.clone();
		Key::new(ctl(PAGE, "empty-import-notes"), KeyKind::Plain)
			.h(tokens.size.key)
			.px(px(14.))
			.child(Words::new("Add files", Role::Key, tokens.text.one).named(PAGE, "empty-import-notes-label"))
			.on_click(move |_, _, cx| import_page.update(cx, |g, cx| g.pick_import_notes(cx)))
			.into_any_element()
	};
	let card = sheet(None, cx)
		.flex()
		.flex_col()
		.max_w(px(460.))
		.px(px(28.))
		.py(px(24.))
		.gap(px(14.))
		.items_center()
		.child(Words::new("Start a lesson or add files to build your graph.", Role::Body, tokens.text.two).named(PAGE, "empty-message").wraps())
		.child(action);
	v_flex()
		.flex_1()
		.min_h_0()
		.w_full()
		.px(pad_x)
		.items_center()
		.justify_center()
		.child(card)
		.into_any_element()
}
