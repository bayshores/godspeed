//! Window frame: full-width bar-dark Top Bar across the top, seamless bar-dark Left Quick File
//! Tree drawer, clean main page canvas with sliding space sub-bar, bar-dark Follow's slip gliding
//! vertically at the foot, seamless bar-dark docked Activity panel, and full-height `28 px`
//! Right-Edge Teacher Strip.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, MouseButton, PinchEvent, Pixels, ScrollEvent, SharedString, TestSupportExt as _, Window, div, px};

use super::menu_row::menu_row;
use super::strip::strip;
use super::top_bar::top_bar;
use crate::frame::{Frame, go_to};
use crate::kit::files_tab::drawer::{DRAWER_BOUNDS, DrawerSpec, attach_drawer_resize, quick_file_tree_drawer};
use crate::kit::keys;
use crate::kit::pane::{PaneBounds, PaneSpec, resizable_pane};
use crate::kit::pan_zoom::Through;
use crate::kit::settings::{tab_key_bare, tab_row_sliding};
use crate::kit::words::{Role, Words};
use crate::kit::{activity, follow_slip, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head, TabCounts, Width};
use crate::look::moves::Move;
use crate::magnifier;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::activity::{ActivityRoom, FollowSlipModel};
use crate::pages::{Place, SpacePage};
use crate::records::plugins_runtime::ShownPlugin;
use crate::records::spaces::Space;

#[cfg(target_os = "macos")]
pub(crate) fn traffic_lights() -> gpui_kit::Point<Pixels> {
	gpui_kit::point(px(16.), px(16.))
}

fn page_without_activity(window: Pixels, strip_w: Pixels) -> Pixels {
	window - strip_w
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
	let viewport = window.viewport_size().width;
	let (strip_w, default_beside, beside) = {
		let tokens = &cx.look().tokens;
		(tokens.size.strip_w, tokens.size.activity, parts.activity_width.map(px).unwrap_or(tokens.size.activity))
	};
	let page_room = page_without_activity(viewport, strip_w);
	let room = ActivityRoom::of(page_room, beside, px(0.));
	let (activity_moves, leave_mv) = {
		let m = &cx.look().moves;
		(m.activity, m.pop.leave)
	};
	let open = parts.activity.is_open();
	let on_one_window_space = matches!(parts.place, Place::Space { page: SpacePage::Progress, .. }) && parts.space_has_files;
	let drawer_open = !on_one_window_space && parts.file_tree.read(cx).open;
	let magnified = parts.magnifier.zoom > 1.;
	let (shown, drawer_shown, map_shown) = window.with_element_namespace("frame", |window| {
		let act_share = motion::to("activity", if open { 1. } else { 0. }, activity_moves.width, Travel::Place, window, cx);
		let drawer_mv = if drawer_open { activity_moves.width } else { leave_mv };
		let drw_share = motion::to("file-drawer", if drawer_open { 1. } else { 0. }, drawer_mv, Travel::Place, window, cx);
		// The mini-map fades in as the page magnifies, and goes at once at 100%, as React's does.
		let map_share = motion::to("mini-map", if magnified { 1. } else { 0. }, cx.look().moves.arrive, Travel::Tone, window, cx);
		(act_share, drw_share, map_share)
	});

	let row = menu_row(&parts, window, cx);
	let bar = top_bar(&parts, window, cx);
	let right_strip = strip(&parts, window, cx);
	let space_tabs = match &parts.head {
		Head::Space { space, page, active_plugin, plugins, counts } if !matches!(*page, Some(SpacePage::Progress | SpacePage::Graph)) => {
			Some(space_tabs_bar(&parts.frame, (space, *page, active_plugin.as_ref(), plugins), *counts, Width::of(page_room), window, cx))
		}
		_ => None,
	};
	let content = activity_content(&parts, room, (open, shown), window, cx);
	let page_bounds = parts.page_bounds.clone();
	let page_area = magnifier::Room::of(parts.page_bounds.get().size);
	let mini_map = magnifier::mini_map(parts.magnifier, page_area, map_shown, &parts.frame, window, cx);
	let frame_pinch = parts.frame.clone();
	let frame_scroll = parts.frame.clone();
	let frame_clear_lit = parts.frame.clone();
	let drawer_takes = page_room < px(820.) || (open && page_room < px(1100.));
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
	let page_column = v_flex().size_full().min_w_0().min_h_0().children(space_tabs).child(div().flex_1().min_h_0().w_full().child(page_stage)).into_any_element();

	let (area, column) = arrange_activity(&parts.frame, room, page_column, content, (open, parts.activity_changed, default_beside, beside, shown), window, cx);
	let slip = animated_follow_slip(&parts.frame, parts.follow_slip.as_ref(), window, cx);
	let tokens = &cx.look().tokens;
	let bar_bg = tokens.surface.bar;
	let main_canvas = v_flex()
		.id(reg_fills("panel", "fills the window height under the top bar"))
		.relative()
		.flex_1()
		.min_w_0()
		.h_full()
		.bg(tokens.surface.page)
		.overflow_hidden()
		.child(div().relative().flex_1().min_h_0().w_full().child(area))
		.children(slip)
		.test_support();

	let mut body = h_flex().relative().flex_1().min_h_0().w_full().children(dock_left).child(main_canvas).children(column).child(right_strip);
	if !drawer_takes && drawer_open && (drawer_shown - 1.).abs() < 0.01 {
		let full_w = parts.file_tree_width.unwrap_or(DRAWER_BOUNDS.initial).clamp(DRAWER_BOUNDS.min, DRAWER_BOUNDS.max);
		body = attach_drawer_resize(body, full_w, &parts.frame, window, cx);
	}
	v_flex().relative().size_full().bg(bar_bg).children(row).child(bar).child(body).into_any_element()
}

fn arrange_activity(
	frame: &Entity<Frame>,
	room: ActivityRoom,
	page_column: AnyElement,
	content: Option<AnyElement>,
	(open, changed, default_beside, beside, shown): (bool, Option<Moment>, Pixels, Pixels, f32),
	window: &mut Window,
	cx: &mut App,
) -> (AnyElement, Option<AnyElement>) {
	let activity_moves = cx.look().moves.activity;
	let (area, column, close_settled) = match (room, content) {
		(ActivityRoom::TakesPage, Some(content)) => {
			let (el, done) = activity::takes_page(page_column, content, open, changed, window, cx);
			(el, None, done)
		}
		(ActivityRoom::Beside { .. }, Some(content)) => {
			let contents = match changed {
				Some(changed) if open => activity_moves.from + (1. - activity_moves.from) * changed.at(activity_moves.contents, activity_moves.after, Travel::Tone, window, cx),
				_ => 1.,
			};
			(page_column, Some(docked_activity(frame, content, open, (default_beside, beside, shown, contents), window, cx)), false)
		}
		(_, None) => (page_column, None, !open && changed.is_some()),
	};
	if close_settled {
		let frame = frame.clone();
		cx.defer(move |cx| frame.update(cx, |frame, _| frame.clear_activity_closed()));
	}
	(area, column)
}

fn activity_content(parts: &FrameParts, room: ActivityRoom, (open, shown): (bool, f32), window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let visible = match room {
		ActivityRoom::TakesPage => open || parts.activity_changed.is_some(),
		ActivityRoom::Beside { .. } => shown > 0.001,
	};
	visible.then(|| activity::content(&parts.frame, &parts.teacher, &parts.watched, &parts.activity_live, (parts.follow, room.hides()), window, cx))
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

/// Seamless bar-dark Activity docked beside the page directly left of the 28 px right-edge strip,
/// with zero left border so it flows cleanly out of the dark strip.
fn docked_activity(frame: &Entity<Frame>, content: AnyElement, open: bool, (default_w, full, shown, contents): (Pixels, Pixels, f32, f32), window: &mut Window, cx: &mut App) -> AnyElement {
	let inner = div().w(full).h_full().opacity(contents).child(content);
	let body = if (shown - 1.).abs() < 0.01 {
		let resize_frame = frame.clone();
		let bounds = PaneBounds { initial: f32::from(default_w), min: 260., max: 560. };
		resizable_pane(
			PaneSpec { page: "activity", thing: "resize".into(), width: f32::from(full), bounds },
			inner,
			Rc::new(move |width, _, cx| resize_frame.update(cx, |frame, cx| frame.set_pane_width("activity", width, cx))),
			window,
			cx,
		)
	} else {
		inner.into_any_element()
	};
	let bar_fill = cx.look().tokens.bar.fill;
	// Held at the strip, as Tauri's clip opens from it: the panel shows more of itself leftward
	// while what it holds stays where it ends, never cut off on the strip's side.
	let held = div().absolute().top_0().right_0().w(full).h_full().child(body);
	let panel = div().id(reg("activity")).relative().size_full().bg(bar_fill).overflow_hidden().child(held).test_support();
	let wrap = div().flex_none().w(full * shown).h_full().child(panel);
	if open { wrap } else { motion::inert(wrap) }.into_any_element()
}

/// The lit "new" tag on the Files tab.
fn new_tag(cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	div()
		.flex()
		.items_center()
		.h(tokens.size.chip)
		.px(px(6.))
		.rounded(tokens.radius.block)
		.bg(tokens.surface.highlight)
		.child(Words::new("new", Role::Small, tokens.text.one).named("head", "tab-files-new").medium())
		.into_any_element()
}

/// Space page tabs (`.lh-tabs` / `.lh-tab`): 17 px Literata words on a 2 px bottom rule, with a
/// `220 ms` sliding `4 px` underline in the space's spot ink (`--lh-spot`).
fn space_tabs_bar(
	frame: &Entity<Frame>,
	(space, page, active_plugin, plugins): (&Space, Option<SpacePage>, Option<&SharedString>, &[ShownPlugin]),
	counts: TabCounts,
	width: Width,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let (spot, side, page_max_w) = {
		let tokens = &cx.look().tokens;
		(tokens.spot(Some(space.color_index)), tokens.space.page_side.at(width), tokens.size.page_max_w)
	};
	let mut picked_idx = None;
	let mut tabs: Vec<AnyElement> = SpacePage::ALL
		.iter()
		.enumerate()
		.map(|(i, &tab)| {
			let thing = format!("tab-{}", tab.name().to_lowercase());
			let picked = page == Some(tab);
			if picked {
				picked_idx = Some(i);
			}
			let place = Place::Space { id: space.id.clone(), page: tab };
			let ink = if picked { cx.look().tokens.text.one } else { cx.look().tokens.text.two };
			let keycap = (tab == SpacePage::Graph).then(|| keys::keycap("jump-graph", ink, "head", "tab-graph-key")).flatten();
			let count = counts.of(tab).map(|count| Words::new(count, Role::Count, spot).named("head", &format!("{thing}-count")));
			let new = (tab == SpacePage::Files && counts.files_new).then(|| new_tag(cx));
			tab_key_bare("head", &thing, tab.name(), picked, cx).gap(px(7.)).children(keycap).children(count).children(new).on_click(go_to(frame, place, window)).into_any_element()
		})
		.collect();
	let base_len = SpacePage::ALL.len();
	for (idx, plugin) in plugins.iter().enumerate() {
		let thing = format!("tab-plugin-{idx}");
		let picked = active_plugin == Some(&plugin.id);
		if picked {
			picked_idx = Some(base_len + idx);
		}
		let place = Place::Plugin { space: space.id.clone(), plugin: plugin.id.clone() };
		tabs.push(tab_key_bare("head", &thing, plugin.label.clone(), picked, cx).on_click(go_to(frame, place, window)).into_any_element());
	}
	let row = tab_row_sliding((reg("head:tabs"), "space-tabs"), tabs, picked_idx, (spot, px(4.)), window, cx)
		.max_w(page_max_w)
		.mx_auto();
	div().id(reg("head")).w_full().flex_none().pt(px(16.)).px(side).child(row).test_support().into_any_element()
}
