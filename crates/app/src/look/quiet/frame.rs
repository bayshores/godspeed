//! Window frame: the top bar across the top, the space's sidebar at the left, the page canvas with
//! its sliding space sub-bar, and Follow's slip gliding up at the page's foot.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, Entity, MouseButton, PinchEvent, ScrollEvent, SharedString, TestSupportExt as _, Window, container_query, div, px};

use super::menu_row::menu_row;
use super::progress::sidebar_lists;
use super::top_bar::{sidebar_key, top_bar};
use crate::frame::{Frame, PeekAt, go_to};
use crate::kit::pan_zoom::Through;
use crate::kit::settings::{tab_key, tab_row_sliding};
use crate::kit::backdrop::backdrop;
use crate::kit::notice::keep_clear;
use crate::kit::words::TipPlace;
use crate::kit::{follow_slip, reg, reg_fills, space_sidebar};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head, Width};
use crate::look::moves::Move;
use crate::magnifier;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::activity::FollowSlipModel;
use crate::pages::Place;
use crate::records::plugins_runtime::ShownPlugin;
use crate::records::spaces::Space;

#[cfg(target_os = "macos")]
pub(crate) fn traffic_lights() -> gpui_kit::Point<gpui_kit::Pixels> {
	gpui_kit::point(px(16.), px(17.))
}

/// Keeps the last Follow slip model and its enter/exit timing so the slip slides smoothly up from
/// the page foot (220–320 ms) and back down (110–160 ms) while pushing the page foot with it.
struct SlipTravel {
	live: bool,
	last: Option<FollowSlipModel>,
	changed: Option<Moment>,
	measured_h: Rc<Cell<f32>>,
}

fn slip_duration(height: f32, entering: bool, cx: &App) -> Move {
	let pop = cx.look().moves.pop;
	if entering {
		let ms = (220. + (height * 0.25).clamp(0., 100.)).round() as u64;
		Move::ms(ms, pop.enter.curve)
	} else {
		let ms = (110. + (height * 0.125).clamp(0., 50.)).round() as u64;
		Move::ms(ms, pop.leave.curve)
	}
}

fn animated_follow_slip(frame: &Entity<Frame>, current: Option<&FollowSlipModel>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let state = window.use_keyed_state(ElementId::Name("frame:follow-slip-travel".into()), cx, |_, _| SlipTravel {
		live: current.is_some(),
		last: current.cloned(),
		changed: None,
		measured_h: Rc::new(Cell::new(44.)),
	});
	let was_live = state.read(cx).live;
	let now_live = current.is_some();
	if now_live != was_live {
		state.update(cx, |s, cx| {
			s.live = now_live;
			if let Some(model) = current {
				s.last = Some(model.clone());
			}
			s.changed = Some(Moment::now(cx));
		});
	} else if let Some(model) = current {
		state.update(cx, |s, _| s.last = Some(model.clone()));
	}
	let (live, changed, measured_cell, model) = {
		let s = state.read(cx);
		(s.live, s.changed, s.measured_h.clone(), s.last.clone())
	};
	let measured_h = measured_cell.get();
	let model = model?;
	let mv = slip_duration(measured_h, live, cx);
	let share = match changed {
		Some(at) => {
			let t = at.at(mv, Duration::ZERO, Travel::Place, window, cx);
			if live { t } else { 1. - t }
		}
		None => if live { 1. } else { 0. },
	};
	if !live && share <= 0.001 {
		state.update(cx, |s, _| {
			s.last = None;
			s.changed = None;
		});
		return None;
	}
	let inner = follow_slip::follow_slip(frame, &model, window, cx);
	let measured_inner = div()
		.w_full()
		.on_prepaint(move |bounds, window, cx| {
			let h = f32::from(bounds.size.height);
			if h > 1. {
				measured_cell.set(h);
			}
			keep_clear(bounds, window, cx);
		})
		.child(inner);
	let measured_inner = if live { measured_inner } else { motion::inert(measured_inner) };
	if share >= 0.999 {
		return Some(measured_inner.into_any_element());
	}
	let visible_h = px(measured_h * share);
	Some(div().w_full().flex_none().h(visible_h).overflow_hidden().child(measured_inner).into_any_element())
}

pub(crate) fn frame(parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let page_room = parts.page_width(window);
	let magnified = parts.magnifier.zoom > 1.;
	// The mini-map fades in as the page magnifies, and goes at once at 100%, as React's does.
	let map_shown = window.with_element_namespace("frame", |window| motion::to("mini-map", if magnified { 1. } else { 0. }, cx.look().moves.arrive, Travel::Tone, window, cx));

	let row = menu_row(&parts, window, cx);
	let bar = top_bar(&parts, window, cx);
	let space_tabs = match &parts.head {
		Head::Space { space, active_plugin: Some(plugin), plugins, .. } => {
			Some(plugin_tabs_bar(&parts.frame, space, plugin, plugins, Width::of(page_room), window, cx))
		}
		_ => None,
	};
	let page_bounds = parts.page_bounds.clone();
	let page_area = magnifier::Room::of(parts.page_bounds.get().size);
	let mini_map = magnifier::mini_map(parts.magnifier, page_area, map_shown, &parts.frame, window, cx);
	let frame_pinch = parts.frame.clone();
	let frame_scroll = parts.frame.clone();
	let frame_clear_lit = parts.frame.clone();
	// The sidebar stands beside the page or lies over it; it is not drawn once it has slid away.
	// Open, it is drawn from its first frame, so its Find field can take the keys at once.
	// Shut, a band at the window's left edge brings it to peek.
	let peek = |at: PeekAt| -> space_sidebar::OnPeek {
		let frame = parts.frame.clone();
		Rc::new(move |over: bool, cx: &mut App| frame.update(cx, |frame, cx| frame.peek_hover(at, over, cx)))
	};
	let (mut spacer, mut under_page, mut panel, mut resize) = (None, None, None, None);
	let peek_band = parts.sidebar.as_ref().filter(|sidebar| sidebar.here && (!sidebar.open || sidebar.peeking)).map(|_| space_sidebar::peek_band(peek(PeekAt::Edge)));
	if let Some(sidebar) = parts.sidebar.as_ref().filter(|sidebar| sidebar.open || sidebar.shown > 0.001) {
		let lists = sidebar_lists(sidebar, window, cx);
		let slide = sidebar.slide();
		let frame = parts.frame.clone();
		let on_close = Rc::new(move |window: &mut Window, cx: &mut App| {
			frame.update(cx, |frame, cx| frame.close_sidebar_over(window, cx));
		});
		spacer = Some(space_sidebar::spacer(&slide));
		under_page = Some(space_sidebar::under_page(&slide, on_close));
		panel = Some(space_sidebar::panel(lists, &slide, peek(PeekAt::Panel), cx));
		resize = (slide.live && sidebar.beside >= 1.).then_some(sidebar.width);
	}
	let sidebar_key = sidebar_key(&parts, cx);

	let shared_sky = parts.shared_sky;
	let page_el = parts.page;
	let magnifier = parts.magnifier;
	let frame_for_page = parts.frame.clone();
	let sky_and_page = container_query(move |size, window, cx| {
		let room = crate::look::compose::Room::of(size);
		let (sky_layer, chrome_layer) = super::graph::shared_sky_layers(&shared_sky, room, window, cx);
		div()
			.relative()
			.size_full()
			.children(sky_layer)
			.child(Through::page(page_el, magnifier, frame_for_page))
			.children(chrome_layer)
			.into_any_element()
	});

	let page_inner = div()
		.id(reg_fills("page", "fills the canvas height under the top bar"))
		.relative()
		.size_full()
		.on_prepaint(move |bounds, _, _| page_bounds.set(bounds))
		.on_mouse_down(MouseButton::Left, move |_, _, cx| {
			frame_clear_lit.update(cx, |frame, cx| frame.clear_lit_targets(cx));
		})
		.on_pinch(move |event: &PinchEvent, _, cx| {
			frame_pinch.update(cx, |frame, cx| frame.pinch_page(event, cx));
		})
		.on_scroll(move |event: &ScrollEvent, _, cx| {
			if event.modifiers.secondary(cx) {
				frame_scroll.update(cx, |frame, cx| frame.scroll_page(event, cx));
			}
		})
		.child(sky_and_page)
		.children(mini_map)
		.test_support()
		.into_any_element();
	let area = v_flex().size_full().min_w_0().min_h_0().children(space_tabs).child(div().flex_1().min_h_0().w_full().child(page_inner));
	let slip = animated_follow_slip(&parts.frame, parts.follow_slip.as_ref(), window, cx);
	let main_canvas = v_flex()
		.id(reg_fills("panel", "fills the window height under the top bar"))
		.relative()
		.flex_1()
		.min_w_0()
		.h_full()
		.overflow_hidden()
		.child(div().relative().flex_1().min_h_0().w_full().child(area))
		.children(slip)
		.test_support();

	// The sidebar stands under the bar, in the body; its key stays on the bar.
	let mut body = h_flex().relative().flex_1().min_h_0().w_full().children(spacer).child(main_canvas).children(under_page).children(panel).children(peek_band);
	if let Some(width) = resize {
		body = space_sidebar::attach_resize(body, width, &parts.frame, window, cx);
	}
	let stage = v_flex().relative().flex_1().min_h_0().w_full().child(bar).child(body).children(sidebar_key);
	v_flex().relative().size_full().child(window_background()).children(row).child(stage).into_any_element()
}

/// The window's own background, painted once behind everything: the fog, the darkness, the tint.
pub(crate) fn window_background() -> impl IntoElement {
	div().id(reg_fills("window-background", "the window's background covers the whole window")).absolute().inset_0().child(backdrop(px(0.)))
}

/// The tabs of a space plugin's page (`Place::Plugin`): its space, the way back, and the plugin. The
/// other plugins are under the top bar's "Plugins", which has room for any number of them.
fn plugin_tabs_bar(
	frame: &Entity<Frame>,
	space: &Space,
	active_plugin: &SharedString,
	plugins: &[ShownPlugin],
	width: Width,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (side, page_max_w) = {
		let tokens = &cx.look().tokens;
		(tokens.space.page_side.at(width), tokens.size.page_max_w)
	};
	let mut tabs: Vec<AnyElement> = vec![
		// The space's name gives way, so the plugin's tab beside it stays in sight.
		tab_key("head", "tab-space", space.name.clone(), false, cx)
			.min_w_0()
			.flex_shrink(1.)
			.cut_tip(space.name.clone(), "head:tab-space", TipPlace::Default)
			.on_click({
				let space = space.id.clone();
				window.listener_for(frame, move |frame, _: &ClickEvent, _, cx| frame.open_space(&space, cx))
			})
			.into_any_element(),
	];
	let open = plugins.iter().find(|plugin| &plugin.id == active_plugin);
	if let Some(plugin) = open {
		let place = Place::Plugin { space: space.id.clone(), plugin: plugin.id.clone() };
		tabs.push(tab_key("head", "tab-plugin", plugin.label.clone(), true, cx).on_click(go_to(frame, place, window)).into_any_element());
	}
	let row = tab_row_sliding((reg("head:tabs"), &format!("space-tabs:{}", space.id)), tabs, open.map(|_| 1), window, cx)
		.max_w(page_max_w)
		.mx_auto();
	div().id(reg("head")).w_full().flex_none().pt(px(16.)).px(side).child(row).test_support().into_any_element()
}
