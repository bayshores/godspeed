//! Window frame: the top bar across the top, the left Quick File Tree drawer, the page canvas with
//! its sliding space sub-bar, and Follow's slip gliding up at the page's foot.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, MouseButton, PinchEvent, ScrollEvent, SharedString, TestSupportExt as _, Window, div, px};

use super::menu_row::menu_row;
use super::top_bar::top_bar;
use crate::frame::{Frame, go_to};
use crate::kit::files_tab::drawer::{DRAWER_BOUNDS, DrawerSpec, attach_drawer_resize, quick_file_tree_drawer};
use crate::kit::pan_zoom::Through;
use crate::kit::settings::{tab_key, tab_row_sliding};
use crate::kit::backdrop::backdrop;
use crate::kit::{follow_slip, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head, Width};
use crate::look::moves::Move;
use crate::magnifier;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::activity::FollowSlipModel;
use crate::pages::{Place, SpacePage};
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
		.on_prepaint(move |bounds, _, _| {
			let h = f32::from(bounds.size.height);
			if h > 1. {
				measured_cell.set(h);
			}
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
	let page_room = window.viewport_size().width;
	let (open_mv, leave_mv) = {
		let m = &cx.look().moves;
		(m.column_open, m.pop.leave)
	};
	let drawer_open = !parts.has_inline_left && parts.file_tree.read(cx).open;
	let magnified = parts.magnifier.zoom > 1.;
	let (drawer_shown, map_shown) = window.with_element_namespace("frame", |window| {
		let drawer_mv = if drawer_open { open_mv } else { leave_mv };
		let drw_share = motion::to("file-drawer", if drawer_open { 1. } else { 0. }, drawer_mv, Travel::Place, window, cx);
		// The mini-map fades in as the page magnifies, and goes at once at 100%, as React's does.
		let map_share = motion::to("mini-map", if magnified { 1. } else { 0. }, cx.look().moves.arrive, Travel::Tone, window, cx);
		(drw_share, map_share)
	});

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
	let drawer_takes = page_room < px(820.);
	let left_drawer = (drawer_shown > 0.001).then(|| build_left_drawer(&parts, drawer_open, drawer_takes, drawer_shown, window, cx)).flatten();

	let page_inner = div()
		.id(reg_fills("page", "fills the canvas height under the top bar"))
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
		.child(Through::page(parts.page, parts.magnifier, parts.frame.clone()))
		.children(mini_map)
		.test_support()
		.into_any_element();
	let (dock_left, page_stage) = match left_drawer {
		Some(drawer) if drawer_takes => (None, drawer),
		Some(drawer) => (Some(drawer), page_inner),
		None => (None, page_inner),
	};
	let area = v_flex().size_full().min_w_0().min_h_0().children(space_tabs).child(div().flex_1().min_h_0().w_full().child(page_stage));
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

	let mut body = h_flex().relative().flex_1().min_h_0().w_full().children(dock_left).child(main_canvas);
	if !drawer_takes && drawer_open && (drawer_shown - 1.).abs() < 0.01 {
		let full_w = parts.file_tree_width.unwrap_or(DRAWER_BOUNDS.initial).clamp(DRAWER_BOUNDS.min, DRAWER_BOUNDS.max);
		body = attach_drawer_resize(body, full_w, &parts.frame, window, cx);
	}
	v_flex().relative().size_full().child(window_background(cx)).children(row).child(bar).child(body).into_any_element()
}

/// The window's own background, painted once behind everything: the fog, the dark layer, the tint.
pub(crate) fn window_background(cx: &App) -> impl IntoElement {
	div().id(reg_fills("window-background", "the window's background covers the whole window")).absolute().inset_0().child(backdrop(px(0.), cx))
}

fn build_left_drawer(parts: &FrameParts, open: bool, takes_page: bool, shown: f32, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let drawer = quick_file_tree_drawer(
		DrawerSpec {
			drawer: &parts.file_tree,
			spaces: &parts.spaces,
			place: &parts.place,
			saved_width: parts.file_tree_width,
			takes_page,
			force_render: shown > 0.001,
		},
		window,
		cx,
	)?;
	if takes_page {
		let wrap = div().size_full().bg(cx.look().tokens.bar.fill).opacity(shown).child(drawer);
		return Some(if open { wrap } else { motion::inert(wrap) }.into_any_element());
	}
	let full_w = parts.file_tree_width.unwrap_or(DRAWER_BOUNDS.initial).clamp(DRAWER_BOUNDS.min, DRAWER_BOUNDS.max);
	let visible_w = px(full_w * shown);
	let bar_fill = cx.look().tokens.bar.fill;
	let wrap = div().flex_none().w(visible_w).h_full().bg(bar_fill).overflow_hidden().child(drawer);
	Some(if open { wrap } else { motion::inert(wrap) }.into_any_element())
}

/// Plugin tab bar shown only when viewing a Space plugin (`Place::Plugin`).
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
	let mut picked_idx = None;
	let mut tabs: Vec<AnyElement> = vec![
		tab_key("head", "tab-space", space.name.clone(), false, cx)
			.on_click(go_to(frame, Place::Space { id: space.id.clone(), page: SpacePage::Progress }, window))
			.into_any_element(),
	];
	for (idx, plugin) in plugins.iter().enumerate() {
		let thing = format!("tab-plugin-{idx}");
		let picked = active_plugin == &plugin.id;
		if picked {
			picked_idx = Some(1 + idx);
		}
		let place = Place::Plugin { space: space.id.clone(), plugin: plugin.id.clone() };
		tabs.push(tab_key("head", &thing, plugin.label.clone(), picked, cx).on_click(go_to(frame, place, window)).into_any_element());
	}
	let row = tab_row_sliding((reg("head:tabs"), "space-tabs"), tabs, picked_idx, window, cx)
		.max_w(page_max_w)
		.mx_auto();
	div().id(reg("head")).w_full().flex_none().pt(px(16.)).px(side).child(row).test_support().into_any_element()
}
