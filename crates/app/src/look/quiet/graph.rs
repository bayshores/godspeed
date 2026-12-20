//! Unified Space Sky + Knowledge Graph layers:
//! - Layer 1 (`sky_layer`): ONE invariant full-bleed constellation canvas anchored behind the
//!   floating workspace panels in Ambient mode and staying bit-for-bit in place as Graph opens.
//! - Layer 3 (`chrome_layer`): Graph interactive overlays (`error_lines`, floating `topic_pane` /
//!   `fact_pane`, `foot_bar`, or `empty_graph` / `Loading` / `Failed`), mounted only while
//!   `graph_share > 0.005` so the canvas box NEVER resizes when Graph opens or closes.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use crate::derive::graph::{
	CamFrame, PANEL_SIDE_W, PANEL_STACK_W, PanelPlace, Rect, nothing_grouped, panel_place, room_above_slip, room_beside_panel, sorts_next_line,
};
use crate::derive::graph_figures::{figures_of, rest_lines};
use crate::derive::graph_layout::{fit_picture, fit_spaces, open_space_top, star_pitch};
use crate::derive::sky_match::match_lesson_topics_slice;
use crate::derive::space_sky::SkyHighlight;
use crate::kit::graph::PAGE;
use crate::kit::graph::bar::{FootInfo, FootLayout, error_lines, foot_bar};
use crate::kit::graph::canvas::{CanvasView, constellation_canvas};
use crate::kit::graph::panels::{fact_pane, topic_pane};
use crate::kit::graph::reveal::{PanelKey, SlipFrame, constellation_reveal, slip_frame};
use crate::kit::keys;
use crate::kit::reg_fills;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, SharedSkyModel};
use crate::look::moves::{Curve, Move};
use crate::motion::glide::glide;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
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
/// Smooth reveal/cover duration for `graph_share` (CSS ease, max <= 0.05/frame at 120 Hz).
const GRAPH_SHARE_MOVE: Move = Move::ms(280, Curve::EASE);

/// Builds `(sky_layer, graph_chrome_layer)` for the exact full-bleed `page_inner` `room`.
pub(super) fn shared_sky_layers(
	sky: &SharedSkyModel,
	room: Room,
	window: &mut Window,
	cx: &mut App,
) -> (Option<AnyElement>, Option<AnyElement>) {
	let graph_share = motion::to("sky:graph-share", if sky.in_graph { 1. } else { 0. }, GRAPH_SHARE_MOVE, Travel::Tone, window, cx).clamp(0., 1.);
	let shown_base = motion::to("sky:shown", if sky.show_sky { 1. } else { 0. }, cx.look().moves.key, Travel::Tone, window, cx).clamp(0., 1.);
	let space_fade = space_switch_fade(sky.space.as_ref(), sky.in_graph, window, cx);
	let sky_shown = if sky.in_graph { shown_base } else { shown_base * space_fade };

	if !sky.in_graph && graph_share <= 0.005 && sky_shown <= 0.005 {
		return (None, None);
	}

	let pad_x = cx.look().tokens.space.page_side.at(room.width);
	let root_id = reg_fills(&format!("{PAGE}:{}", room.width.name()), "graph chrome fills the page area");
	let model = sky.graph.as_ref();

	match &model.data {
		Read::Waiting { .. } => {
			let chrome = (graph_share > 0.005).then(|| wrap_chrome(loading_view(root_id, window, cx), graph_share, sky.in_graph));
			(None, chrome)
		}
		Read::Failed(why) => {
			let chrome = (graph_share > 0.005).then(|| wrap_chrome(failed_view(model, why, pad_x, root_id, cx), graph_share, sky.in_graph));
			(None, chrome)
		}
		Read::Ready(data) => ready_layers(sky, data, (room, pad_x, root_id), (graph_share, sky_shown), window, cx),
	}
}

/// Cross-fades the ambient sky cleanly (`moves.key` = 240 ms ease; 100 ms linear under Reduce Motion)
/// when switching directly between two different open spaces.
fn space_switch_fade(space: Option<&SharedString>, in_graph: bool, window: &mut Window, cx: &mut App) -> f32 {
	let state = window.use_keyed_state("sky:space-switch", cx, |_, _| (space.cloned(), None::<Moment>));
	let (prev_space, started) = state.read(cx).clone();
	let next_started = if prev_space.as_ref() != space {
		let began = (!in_graph && prev_space.is_some() && space.is_some()).then(|| Moment::now(cx));
		state.update(cx, |s, _| *s = (space.cloned(), began));
		began
	} else {
		started
	};
	let Some(began) = next_started else {
		return 1.;
	};
	let t = began.at(cx.look().moves.key, Duration::ZERO, Travel::Tone, window, cx).clamp(0., 1.);
	if t >= 1. {
		state.update(cx, |s, _| s.1 = None);
	}
	t
}

fn wrap_chrome(content: AnyElement, graph_share: f32, live: bool) -> AnyElement {
	let layer = div().absolute().inset_0().opacity(graph_share).child(content);
	if live { layer.into_any_element() } else { motion::inert(layer).into_any_element() }
}

fn loading_view(root_id: gpui_kit::ElementId, window: &mut Window, cx: &mut App) -> AnyElement {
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

fn failed_view(model: &GraphModel, why: &str, pad_x: gpui_kit::Pixels, root_id: gpui_kit::ElementId, cx: &App) -> AnyElement {
	let retry_page = model.page.clone();
	let retry = keys::plain(PAGE, "load-retry", "Try again", cx).on_click(move |_, _, cx| retry_page.update(cx, |g, cx| g.reload(cx)));
	let tokens = &cx.look().tokens;
	v_flex()
		.id(root_id)
		.occlude()
		.size_full()
		.px(pad_x)
		.py(px(24.))
		.gap(px(12.))
		.child(Words::new("Couldn't load your graph.", Role::Body, tokens.error_ink()).named(PAGE, "load-failed").wraps())
		.child(Words::new(why.to_owned(), Role::Ui, tokens.text.two).named(PAGE, "load-failed-detail").wraps())
		.child(h_flex().child(retry))
		.test_support()
		.into_any_element()
}

fn ready_layers(
	sky: &SharedSkyModel,
	data: &GraphData,
	(room, pad_x, root_id): (Room, gpui_kit::Pixels, gpui_kit::ElementId),
	(graph_share, sky_shown): (f32, f32),
	window: &mut Window,
	cx: &mut App,
) -> (Option<AnyElement>, Option<AnyElement>) {
	let model = sky.graph.as_ref();
	let has_facts = !data.facts.is_empty();
	let show_chrome = graph_share > 0.005;
	let top = show_chrome.then(|| error_lines(model, pad_x, cx)).flatten();

	if data.topics.is_empty() || !has_facts {
		let chrome = show_chrome.then(|| {
			let empty = v_flex().id(root_id).size_full().children(top).child(empty_graph(model, pad_x, cx)).test_support().into_any_element();
			wrap_chrome(empty, graph_share, sky.in_graph)
		});
		return (None, chrome);
	}

	let (room_w, room_h) = (f32::from(room.size.width).max(320.), f32::from(room.size.height).max(240.));
	let pad_x_f = f32::from(pad_x);
	let foot_layout = cached_foot_layout(room_w, pad_x, window, cx);
	let foot_h = foot_layout.height(cx);
	let base_room = Rect { x0: pad_x_f, x1: (room_w - pad_x_f).max(pad_x_f + 240.), y0: 0., y1: (room_h - foot_h).max(160.) };

	let selected_topic = show_chrome.then(|| model.selected_topic.as_deref().and_then(|id| data.topics.iter().find(|t| t.id.as_ref() == id))).flatten();
	let selected_fact = show_chrome.then(|| model.selected_fact.as_deref().and_then(|id| data.facts.iter().find(|f| f.id.as_ref() == id))).flatten();
	let has_panel = selected_fact.is_some() || selected_topic.is_some();
	let place = panel_place(room_w, room_h);
	let alone = has_panel && place == PanelPlace::Alone;
	let side = place == PanelPlace::Side;
	let top_h = if top.is_some() { 44. } else { 0. };
	let under_est_h = (room_h * 0.36).clamp(180., 320.);
	let measured_slip = window.use_keyed_state("graph:under-slip-h", cx, |_, _| Rc::new(Cell::new(0.0_f32))).read(cx).clone();
	let under_h = if measured_slip.get() > 40. { measured_slip.get() } else if has_panel && place == PanelPlace::Under { under_est_h } else { 0. };

	let mut free_room = if has_panel && side {
		room_beside_panel(base_room)
	} else if has_panel && place == PanelPlace::Under {
		room_above_slip(base_room, under_h + SLIP_TOP)
	} else {
		base_room
	};
	if top_h > 0. {
		free_room.y0 = free_room.y0.max(top_h).min(free_room.y1 - 80.);
	}

	let base_scene = cached_scene(model, data, (room_w, room_h), base_room, free_room, cx);
	let now = cx.background_executor().now();
	let (cam, scene) = model.page.update(cx, |g, cx| g.current_cam(&base_scene, now, window, cx));
	let reveal = constellation_reveal(&model.page.read(cx).reveal, &scene.sky, now, window, cx);
	let others = model.page.read(cx).others_shown(now, window, cx);

	let target_key = if let Some(fact) = selected_fact {
		Some(PanelKey::Fact { fact_id: fact.id.clone(), topic_id: selected_topic.map(|t| t.id.clone()) })
	} else {
		selected_topic.map(|t| PanelKey::Topic(t.id.clone()))
	};
	let body_h = (room_h - top_h - foot_h).max(160.);
	let travel = if side { (body_h * 0.6).clamp(300., 560.) } else { under_h.max(under_est_h) };
	let slip_info = if show_chrome {
		slip_frame(target_key, travel, window, cx)
	} else {
		SlipFrame { shown: None, motion: crate::kit::graph::reveal::PanelMotion::Still, started: None, offset_y: px(0.), closing: false }
	};

	let lesson_highlight = if graph_share < 0.995
		&& let Some(focus) = &sky.lesson_focus
	{
		cached_lesson_highlight(model.page.read(cx).data_version, data, focus, window, cx)
	} else {
		Rc::default()
	};
	let note = (show_chrome && nothing_grouped(&data.topics) && !data.grouping)
		.then(|| sorts_next_line(&model.teacher, data.real_fact_count(), data.min_facts_for_topics));

	let sky_layer = (sky_shown > 0.005 && (!alone || slip_info.closing)).then(|| {
		let view = CanvasView { note, reveal, others, graph_share, sky_shown, interactive: sky.in_graph, lesson_highlight };
		div().absolute().inset_0().child(constellation_canvas(model, data, Rc::clone(&scene), cam, view, window, cx)).into_any_element()
	});

	let chrome_layer = show_chrome.then(|| {
		let chrome = build_chrome_layer(
			sky,
			data,
			(&scene, cam, now),
			ChromeLayout { room_w, room_h, pad_x, top_h, foot_h, body_h, place, alone, side, root_id, foot_layout, measured_slip },
			(top, &slip_info),
			window,
			cx,
		);
		wrap_chrome(chrome, graph_share, sky.in_graph)
	});

	(sky_layer, chrome_layer)
}

/// Caches `FootLayout` by `(room_w, pad_x, text_grow)` so scroll ticks skip foot text shaping.
fn cached_foot_layout(room_w: f32, pad_x: gpui_kit::Pixels, window: &mut Window, cx: &mut App) -> FootLayout {
	let key = (room_w.round() as u32, f32::from(pad_x).to_bits(), cx.look().tokens.text_grow().to_bits());
	let cache = window.use_keyed_state("sky:foot-layout", cx, |_, _| None::<((u32, u32, u32), FootLayout)>);
	if let Some((prev, layout)) = cache.read(cx).as_ref()
		&& *prev == key
	{
		return layout.clone();
	}
	let layout = FootLayout::of(room_w, pad_x, window, cx);
	cache.update(cx, |slot, _| *slot = Some((key, layout.clone())));
	layout
}

/// Caches live lesson topic matching by `(data_version, lesson_focus)` so scroll ticks skip matching.
fn cached_lesson_highlight(
	data_version: u64,
	data: &GraphData,
	focus: &Rc<crate::derive::space_sky::LessonFocus>,
	window: &mut Window,
	cx: &mut App,
) -> Rc<SkyHighlight> {
	type Key = (u64, Rc<crate::derive::space_sky::LessonFocus>);
	let cache = window.use_keyed_state("sky:lesson-highlight", cx, |_, _| None::<(Key, Rc<SkyHighlight>)>);
	if let Some(((ver, prev_focus), hi)) = cache.read(cx).as_ref()
		&& *ver == data_version
		&& (Rc::ptr_eq(prev_focus, focus) || **prev_focus == **focus)
	{
		return Rc::clone(hi);
	}
	let hi = Rc::new(match_lesson_topics_slice(&data.topics, focus));
	cache.update(cx, |slot, _| *slot = Some(((data_version, Rc::clone(focus)), Rc::clone(&hi))));
	hi
}

struct ChromeLayout {
	room_w: f32,
	room_h: f32,
	pad_x: gpui_kit::Pixels,
	top_h: f32,
	foot_h: f32,
	body_h: f32,
	place: PanelPlace,
	alone: bool,
	side: bool,
	root_id: gpui_kit::ElementId,
	foot_layout: FootLayout,
	measured_slip: Rc<Cell<f32>>,
}

fn build_chrome_layer(
	sky: &SharedSkyModel,
	data: &GraphData,
	(scene, cam, now): (&Rc<CachedScene>, crate::derive::graph::Cam, std::time::Instant),
	l: ChromeLayout,
	(top, slip_info): (Option<AnyElement>, &SlipFrame),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let model = sky.graph.as_ref();
	let in_view = if l.alone || model.page.read(cx).changing_spaces(now, cx) {
		None
	} else {
		model.page.read(cx).in_view(&scene.sky, scene.frame, cam, scene.nn, &scene.figures)
	};
	let room_most = match l.place {
		PanelPlace::Side => (l.body_h - SIDE_TOP_ROOM).max(120.),
		PanelPlace::Under => (l.room_h - l.top_h - l.foot_h - SLIP_TOP).max(120.),
		PanelPlace::Alone => (l.room_h - l.top_h - l.foot_h - ALONE_PAD * 2.).max(120.),
	};
	let fit = PanelFit {
		stacked: l.room_w < PANEL_STACK_W || l.side,
		alone: l.alone,
		most: match l.place {
			PanelPlace::Side => room_most,
			PanelPlace::Under => room_most.min(320.),
			PanelPlace::Alone => room_most.min(640.),
		},
		room: room_most,
	};
	let moving_panel = build_moving_panel(model, data, slip_info, fit, window, cx);
	let body = arrange_chrome(moving_panel, l.place, l.pad_x, l.measured_slip, sky.in_graph && !slip_info.closing);
	let topic_count = data.topics.iter().filter(|t| !t.ungrouped).count();
	let fact_count = data.real_fact_count();
	let matched_facts = model.matches.as_ref().map_or(0, |m| data.facts.iter().filter(|f| !data.fact_is_sketched(f) && m.facts.contains(f.id.as_ref())).count());
	let zoom = (!l.alone).then_some((cam, scene.top_zoom()));
	let foot = foot_bar(model, FootInfo { topic_count, fact_count, matched_facts, in_view: in_view.as_ref(), can_list_facts: data.can_list_facts(), zoom }, &l.foot_layout, l.pad_x, window, cx);
	let top = top.map(|el| div().w_full().when(sky.in_graph, |d| d.occlude()).child(el));
	let foot = div().w_full().flex_none().when(sky.in_graph, |d| d.occlude()).child(foot);
	v_flex().id(l.root_id).size_full().min_h_0().children(top).child(body).child(foot).test_support().into_any_element()
}

/// Overlay body for Graph chrome above the full-bleed canvas: non-occluding center passes all
/// mouse events through to Layer 1, while only the floating panel / slip / alone card occludes.
fn arrange_chrome(panel: Option<AnyElement>, place: PanelPlace, pad_x: gpui_kit::Pixels, measured_slip: Rc<Cell<f32>>, occlude: bool) -> AnyElement {
	match place {
		PanelPlace::Alone if panel.is_some() => {
			v_flex().flex_1().min_h_0().w_full().px(pad_x).py(px(ALONE_PAD)).when(occlude, |d| d.occlude()).children(panel).into_any_element()
		}
		PanelPlace::Side => {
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
					.child(div().w_full().when(occlude, |d| d.occlude()).child(p))
			});
			div().flex_1().min_h_0().w_full().relative().children(float).into_any_element()
		}
		_ => {
			let slip = panel.map(|p| {
				let measure = measured_slip.clone();
				div()
					.flex_none()
					.w_full()
					.px(pad_x)
					.pt(px(SLIP_TOP))
					.when(occlude, |d| d.occlude())
					.on_prepaint(move |bounds, window, _| {
						let h = f32::from(bounds.size.height);
						if (measure.replace(h) - h).abs() > 1. {
							crate::motion::redraw_next_frame(window);
						}
					})
					.child(p)
			});
			v_flex().flex_1().min_h_0().w_full().child(div().flex_1().min_h_0().w_full()).children(slip).into_any_element()
		}
	}
}

/// The scene for a full-bleed canvas of `(canvas_w, canvas_h)` fitted inside `base_room`, with
/// camera flights targeting `free_room`. Built once per `(data_version, canvas_w, canvas_h)`:
/// opening/closing a Graph panel only updates `frame.room` without re-laying out the sky!
fn cached_scene(model: &GraphModel, data: &GraphData, (canvas_w, canvas_h): (f32, f32), base_room: Rect, free_room: Rect, cx: &App) -> Rc<CachedScene> {
	let g = model.page.read(cx);
	let cache_key = (g.data_version, canvas_w.round() as u32, canvas_h.round() as u32);
	let mut cache = g.scene_cache.borrow_mut();
	if let Some((key, cached)) = cache.as_mut()
		&& *key == cache_key
		&& (cached.frame.base_room.x0 - base_room.x0).abs() < 0.5
		&& (cached.frame.base_room.x1 - base_room.x1).abs() < 0.5
		&& (cached.frame.base_room.y1 - base_room.y1).abs() < 0.5
	{
		if cached.frame.room != free_room {
			*cached = Rc::new(CachedScene { frame: CamFrame { room: free_room, ..cached.frame }, ..(**cached).clone() });
		}
		return Rc::clone(cached);
	}
	let (fit_w, fit_h) = (base_room.width(), base_room.height());
	let (sky, scale) = if data.blocks.is_empty() { fit_picture(&data.topics, &data.topic_links, &data.facts, fit_w, fit_h) } else { fit_spaces(data, fit_w, fit_h) };
	let nn = star_pitch(&sky);
	let sketched_topics: HashSet<String> = data.path_topics.iter().filter(|(_, meta)| meta.sketched_stars).map(|(id, _)| id.to_string()).collect();
	let chains = data.snapshot.as_ref().map_or(&[][..], |s| s.chains.as_slice());
	let figures = figures_of(&sky, chains, nn, &sketched_topics);
	let rest_edges = rest_lines(&sky, &data.topic_links);
	let facts: HashMap<String, GraphFactRecord> = data.facts.iter().map(|f| (f.id.to_string(), f.clone())).collect();
	let cam_frame = CamFrame { w: canvas_w, h: canvas_h, scale, sky_w: sky.width, sky_h: sky.height, base_room, room: free_room };
	let open_top = open_space_top(&sky, model.scope.as_deref(), (fit_w, fit_h));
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

fn build_moving_panel(model: &GraphModel, data: &GraphData, slip_info: &SlipFrame, fit: PanelFit, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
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
	let inner = if !fit.alone { glide("graph-slip", panel_el, window, cx) } else { panel_el };
	let body = div().w_full().relative().top(slip_info.offset_y).child(inner);
	let body = if slip_info.closing { crate::motion::inert(body) } else { body };
	Some(div().w_full().overflow_hidden().child(body).into_any_element())
}

fn empty_graph(model: &GraphModel, pad_x: gpui_kit::Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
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
