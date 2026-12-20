//! Layout for the Graph page (`SpacePage::Graph` and `Place::Graph`):
//! - Waiting (its line shows only after 240 ms), Failed with Try again, and Empty with New chat
//!   and Add files.
//! - Active: the constellation drawn straight on the window's background, a topic's or fact's
//!   panel floating at its left on a wide room (docked under it on a narrower one, in its place
//!   on a short one), and the foot with counts, All facts, Whole space and zoom. All facts is a
//!   sheet drawn with the window's dialogs (`kit::graph::all_facts`).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, Window, div, px};

use crate::derive::graph::{CamFrame, PANEL_SIDE_W, PANEL_STACK_W, PanelPlace, Rect, nothing_grouped, panel_place, room_beside_panel, sorts_next_line};
use crate::derive::graph_figures::{figures_of, rest_lines};
use crate::derive::graph_layout::{fit_picture, fit_spaces, open_space_top, star_pitch};
use crate::kit::graph::PAGE;
use crate::kit::graph::bar::{FootInfo, FootLayout, error_lines, foot_bar};
use crate::kit::graph::canvas::constellation_canvas;
use crate::kit::graph::panels::{fact_pane, topic_pane};
use crate::kit::graph::reveal::{PanelKey, constellation_reveal, slip_frame};
use crate::kit::keys;
use crate::kit::reg_fills;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::motion::Travel;
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::pages::graph::{CachedScene, GraphModel};
use crate::records::Read;
use crate::records::graph::{GraphData, GraphFactRecord};

/// How long a read waits before it says the graph is loading.
const LOADING_AFTER: Duration = Duration::from_millis(240);
/// A panel floating beside the picture keeps this far from the picture's top.
const SIDE_TOP_ROOM: f32 = 24.;
/// The gap over a slip docked under the picture.
const SLIP_TOP: f32 = 8.;
/// The room around a panel in the picture's place.
const ALONE_PAD: f32 = 8.;

/// Composes the Knowledge Graph page for `room`.
pub(crate) fn graph(model: &GraphModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let pad_x = cx.look().tokens.space.page_side.at(room.width);
	let root_id = reg_fills(&format!("{PAGE}:{}", room.width.name()), "graph fills the page area");

	match &model.data {
		Read::Waiting { .. } => {
			// A quick read shows nothing; the line fades in only once the wait is long enough to notice.
			let began = Moment::first_drawn(gpui_kit::ElementId::Name("graph:loading".into()), window, cx);
			let shown = began.at(cx.look().moves.arrive, LOADING_AFTER, Travel::Tone, window, cx);
			let tokens = &cx.look().tokens;
			v_flex()
				.id(root_id)
				.size_full()
				.items_center()
				.justify_center()
				.child(div().opacity(shown).child(Words::new("Loading your graph…", Role::Body, tokens.text.two).named(PAGE, "loading")))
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
				.child(Words::new("Couldn't load your graph.", Role::Body, tokens.error_ink()).named(PAGE, "load-failed").wraps())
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
	let has_facts = !data.facts.is_empty();
	let top = error_lines(model, pad_x, cx);

	if data.topics.is_empty() || !has_facts {
		return v_flex()
			.id(root_id)
			.size_full()
			.children(top)
			.child(empty_graph(model, pad_x, cx))
			.test_support()
			.into_any_element();
	}

	let room_w = f32::from(room.size.width).max(320.);
	let room_h = f32::from(room.size.height).max(240.);
	let selected_topic = model.selected_topic.as_deref().and_then(|id| data.topics.iter().find(|t| t.id.as_ref() == id));
	let selected_fact = model.selected_fact.as_deref().and_then(|id| data.facts.iter().find(|f| f.id.as_ref() == id));
	let has_panel = selected_fact.is_some() || selected_topic.is_some();
	let place = panel_place(room_w, room_h);
	let alone = has_panel && place == PanelPlace::Alone;
	let side = place == PanelPlace::Side;

	let top_h = if top.is_some() { 44. } else { 0. };
	// The foot's lines depend on the width alone, so its height is known before it is drawn.
	let foot_layout = FootLayout::of(room_w, pad_x, window, cx);
	let foot_h = foot_layout.height(cx);
	let panel_est_h = if has_panel && place == PanelPlace::Under { (room_h * 0.36).clamp(180., 320.) } else { 0. };
	let drawn = model.page.read(cx).last_canvas_bounds.get().size;
	let fallback_w = (room_w - f32::from(pad_x) * 2.).max(240.);
	let fallback_h = (room_h - top_h - foot_h - panel_est_h).max(160.);
	let (canvas_w, canvas_h) = if f32::from(drawn.width) > 40. && f32::from(drawn.height) > 40. && !alone {
		(f32::from(drawn.width), f32::from(drawn.height))
	} else {
		(fallback_w, fallback_h)
	};
	// A panel floating at the picture's left leaves the picture the room beside it.
	let free = (side && has_panel).then(|| room_beside_panel(canvas_w, canvas_h));

	let base_scene = cached_scene(model, data, (canvas_w, canvas_h), free, cx);
	// The clock is read once per draw: the flight, the fade and the way back all go by this time.
	let now = cx.background_executor().now();
	let (cam, scene) = model.page.update(cx, |g, cx| g.current_cam(&base_scene, now, window, cx));
	let max_zoom = scene.top_zoom();
	let in_view = if alone || model.page.read(cx).changing_spaces(now, cx) { None } else { model.page.read(cx).in_view(&scene.sky, scene.frame, cam, scene.nn, &scene.figures) };
	let reveal = constellation_reveal(&model.page.read(cx).reveal, &scene.sky, now, window, cx);

	let note = (nothing_grouped(&data.topics) && !data.grouping).then(|| sorts_next_line(&model.teacher, data.real_fact_count(), data.min_facts_for_topics));

	let target_key = if let Some(fact) = selected_fact {
		Some(PanelKey::Fact { fact_id: fact.id.clone(), topic_id: selected_topic.map(|t| t.id.clone()) })
	} else {
		selected_topic.map(|t| PanelKey::Topic(t.id.clone()))
	};
	// The panel travels by about its own height: a floating panel is taller than the slip, and a
	// longer guess only starts it further below the cut at the picture's foot.
	let travel = if side { (canvas_h * 0.6).clamp(300., 560.) } else { panel_est_h };
	let slip_info = slip_frame(target_key, travel, window, cx);
	// The most the panel may take, its tab included: the picture's height beside it, or what the
	// room holds over the foot under the picture or in its place.
	let room_most = match place {
		PanelPlace::Side => canvas_h - SIDE_TOP_ROOM,
		PanelPlace::Under => room_h - top_h - foot_h - SLIP_TOP,
		PanelPlace::Alone => room_h - top_h - foot_h - ALONE_PAD * 2.,
	};
	// The panel's own narrow layout serves a narrow room and the side panel's 600 points alike.
	let fit = PanelFit {
		stacked: room_w < PANEL_STACK_W || side,
		alone,
		most: match place {
			PanelPlace::Side => room_most,
			PanelPlace::Under => room_most.min(320.),
			PanelPlace::Alone => room_most.min(640.),
		},
		room: room_most,
	};
	let moving_panel = build_moving_panel(model, data, &slip_info, fit, window, cx);

	let others = model.page.read(cx).others_shown(now, window, cx);
	let picture = (!alone || slip_info.closing).then(|| constellation_canvas(model, data, scene, cam, (note, reveal, others), window, cx));
	let body = arrange(picture, moving_panel, side, pad_x);

	let topic_count = data.topics.iter().filter(|t| !t.ungrouped).count();
	let fact_count = data.real_fact_count();
	let matched_facts = model.matches.as_ref().map_or(0, |m| data.facts.iter().filter(|f| !data.fact_is_sketched(f) && m.facts.contains(f.id.as_ref())).count());
	let can_list_facts = data.snapshot.as_ref().is_some_and(|s| !s.propositions.is_empty());
	let zoom = (!alone).then_some((cam, max_zoom));
	let foot = foot_bar(
		model,
		FootInfo { has_canvas: true, topic_count, fact_count, matched_facts, in_view: in_view.as_ref(), can_list_facts, zoom },
		&foot_layout,
		pad_x,
		window,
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

/// The picture with its panel: the panel in the picture's place when there is no picture, floating
/// at the picture's left when `side`, else docked under it as a slip.
fn arrange(picture: Option<AnyElement>, panel: Option<AnyElement>, side: bool, pad_x: gpui_kit::Pixels) -> AnyElement {
	let Some(picture) = picture else {
		return v_flex().flex_1().min_h_0().w_full().px(pad_x).py(px(ALONE_PAD)).children(panel).into_any_element();
	};
	if side {
		// The panel floats over the picture's left, travelling up from the picture's foot and cut there.
		let float = panel.map(|p| {
			div()
				.id(reg_fills("graph:panel-float", "the floating panel's column reaches the picture's top, so its travel is cut at the picture's foot"))
				.absolute()
				.top_0()
				.bottom_0()
				.left(pad_x)
				.w(px(PANEL_SIDE_W))
				.overflow_hidden()
				.flex()
				.flex_col()
				.justify_end()
				.child(div().w_full().occlude().child(p))
		});
		return div().flex_1().min_h_0().w_full().px(pad_x).relative().child(picture).children(float).into_any_element();
	}
	let slip = panel.map(|p| div().flex_none().w_full().px(pad_x).pt(px(SLIP_TOP)).child(p));
	v_flex().flex_1().min_h_0().w_full().child(div().flex_1().min_h_0().w_full().px(pad_x).child(picture)).children(slip).into_any_element()
}

/// The scene for a canvas of `canvas_w` by `canvas_h`, its camera kept to the room `free` leaves
/// (the whole canvas when `None`). The layout is built once per canvas shape; a panel opening or
/// closing only changes the room.
fn cached_scene(model: &GraphModel, data: &GraphData, (canvas_w, canvas_h): (f32, f32), free: Option<Rect>, cx: &App) -> Rc<CachedScene> {
	let g = model.page.read(cx);
	let cache_key = (g.data_version, canvas_w.round() as u32, canvas_h.round() as u32);
	let mut cache = g.scene_cache.borrow_mut();
	if let Some((key, cached)) = cache.as_mut()
		&& *key == cache_key
	{
		let room = free.unwrap_or_else(|| CamFrame::new((cached.frame.w, cached.frame.h), cached.frame.scale, (cached.frame.sky_w, cached.frame.sky_h)).room);
		if cached.frame.room != room {
			*cached = Rc::new(CachedScene { frame: CamFrame { room, ..cached.frame }, ..(**cached).clone() });
		}
		return Rc::clone(cached);
	}
	let (sky, scale) = if data.blocks.is_empty() { fit_picture(&data.topics, &data.topic_links, &data.facts, canvas_w, canvas_h) } else { fit_spaces(data, canvas_w, canvas_h) };
	let nn = star_pitch(&sky);
	let sketched_topics: HashSet<String> = data.path_topics.iter().filter(|(_, meta)| meta.sketched_stars).map(|(id, _)| id.to_string()).collect();
	let chains = data.snapshot.as_ref().map_or(&[][..], |s| s.chains.as_slice());
	let figures = figures_of(&sky, chains, nn, &sketched_topics);
	let rest_edges = rest_lines(&sky, &data.topic_links);
	let facts: HashMap<String, GraphFactRecord> = data.facts.iter().map(|f| (f.id.to_string(), f.clone())).collect();
	let whole = CamFrame::new((canvas_w, canvas_h), scale, (sky.width, sky.height));
	let cam_frame = CamFrame { room: free.unwrap_or(whole.room), ..whole };
	let open_top = open_space_top(&sky, model.scope.as_deref(), (canvas_w, canvas_h));
	let built = Rc::new(CachedScene {
		sky: Rc::new(sky),
		frame: cam_frame,
		nn,
		open_top,
		figures: Rc::new(figures),
		rest_edges,
		facts: Rc::new(facts),
		sketched_topics: Rc::new(sketched_topics),
	});
	*cache = Some((cache_key, Rc::clone(&built)));
	built
}

/// How a panel fits the room: its narrow layout, whether it takes the picture's place, the most
/// it grows before it scrolls, and the most it may ever take, its tab included.
struct PanelFit {
	stacked: bool,
	alone: bool,
	most: f32,
	room: f32,
}

fn build_moving_panel(model: &GraphModel, data: &GraphData, slip_info: &crate::kit::graph::reveal::SlipFrame, fit: PanelFit, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let panel_el = slip_info.shown.as_ref().and_then(|key| match key {
		PanelKey::Fact { fact_id, topic_id } => {
			let fact = data.facts.iter().find(|f| &f.id == fact_id)?;
			let topic = topic_id.as_deref().and_then(|tid| data.topics.iter().find(|t| t.id.as_ref() == tid));
			Some(fact_pane(model, data, (fact, topic), (fit.stacked, fit.alone, fit.most, fit.room), (slip_info.motion, slip_info.started), window, cx))
		}
		PanelKey::Topic(topic_id) => {
			let topic = data.topics.iter().find(|t| &t.id == topic_id)?;
			Some(topic_pane(model, data, topic, (fit.stacked, fit.most), (slip_info.motion, slip_info.started), window, cx))
		}
	})?;
	// Keep the slip inside `glide("graph-slip", ...)` while open so its height is already
	// measured before a `PanelMotion::Swap`, allowing swap transitions to glide smoothly.
	let inner = if !fit.alone { glide("graph-slip", panel_el, window, cx) } else { panel_el };
	let body = div().w_full().relative().top(slip_info.offset_y).child(inner);
	let body = if slip_info.closing { crate::motion::inert(body) } else { body };
	Some(div().w_full().overflow_hidden().child(body).into_any_element())
}

fn empty_graph(model: &GraphModel, pad_x: gpui_kit::Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	// A space's graph grows from its chats and the files on its page. Every chat is in a space, so
	// the Unsorted graph grows only from the notes added here.
	let (message, keys) = if let Some(space_id) = &model.scope {
		let (chat_frame, chat_space) = (model.frame.clone(), space_id.clone());
		let new_chat = keys::plain(PAGE, "empty-new-chat", "New chat", cx).on_click(move |_, window, cx| {
			chat_frame.update(cx, |f, cx| f.go_new_chat(chat_space.clone(), true, window, cx));
		});
		let (files_frame, files_space) = (model.frame.clone(), space_id.clone());
		let add_files = keys::plain(PAGE, "empty-add-files", "Add files", cx).on_click(move |_, _, cx| files_frame.update(cx, |f, cx| f.add_files_to_space(files_space.clone(), cx)));
		("Start a chat or add files to build your graph.", h_flex().gap(px(8.)).child(new_chat).child(add_files))
	} else {
		let import_page = model.page.clone();
		let add_notes = keys::plain(PAGE, "empty-import-notes", "Add files", cx).on_click(move |_, _, cx| import_page.update(cx, |g, cx| g.pick_import_notes(cx)));
		("Files you add here build this graph, and each chat builds the graph of its space.", h_flex().child(add_notes))
	};
	v_flex()
		.flex_1()
		.min_h_0()
		.w_full()
		.px(pad_x)
		.items_center()
		.justify_center()
		.gap(px(16.))
		.child(div().max_w(px(460.)).text_center().child(Words::new(message, Role::Body, tokens.text.two).named(PAGE, "empty-message").wraps()))
		.child(keys)
		.into_any_element()
}
