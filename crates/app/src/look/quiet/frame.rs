//! `v0.6.83` ("Book + Color") window frame: full-width `#000000` Top Bar across the top,
//! full-height `28 px` Right-Edge Teacher Strip down the right edge under the bar, and the page
//! canvas (`.lh-page`, optional `.lh-tabs` space sub-bar, docked Activity panel beside the page,
//! optional Quick File Tree drawer, and bar-dark Follow's slip along the foot).

use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, MouseButton, PinchEvent, Pixels, ScrollEvent, SharedString, TestSupportExt as _, Window, div, px};

use super::strip::strip;
use super::top_bar::top_bar;
use crate::frame::{Frame, go_to};
use crate::kit::files_tab::drawer::{DrawerSpec, quick_file_tree_drawer};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pane::{PaneBounds, PaneSpec, resizable_pane};
use crate::kit::words::{Role, Words};
use crate::kit::{activity, ctl, follow_slip, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head, Width};
use crate::motion::{self, Travel};
use crate::pages::activity::ActivityRoom;
use crate::pages::{Place, SpacePage};
use crate::records::plugins_runtime::ShownPlugin;
use crate::records::spaces::Space;

#[cfg(target_os = "macos")]
pub(crate) fn traffic_lights() -> gpui_kit::Point<Pixels> {
	gpui_kit::point(px(16.), px(16.))
}

/// The page's width without Activity: the window less the 28 px right-edge strip.
fn page_without_activity(window: Pixels, strip_w: Pixels) -> Pixels {
	window - strip_w
}

pub(crate) fn frame(parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let (strip_w, default_beside, beside) = {
		let tokens = &cx.look().tokens;
		(tokens.size.strip_w, tokens.size.activity, parts.activity_width.map(px).unwrap_or(tokens.size.activity))
	};
	let page_room = page_without_activity(viewport, strip_w);
	let room = ActivityRoom::of(page_room, beside, px(0.));
	let moves = cx.look().moves.activity;
	let open = parts.activity.is_open();
	let shown = window.with_element_namespace("frame", |window| {
		let share = if open { 1. } else { 0. };
		motion::to("activity", share, moves.width, Travel::Place, window, cx)
	});

	let bar = top_bar(&parts, window, cx);
	let right_strip = strip(&parts, window, cx);
	let space_tabs = match &parts.head {
		Head::Space { space, page, active_plugin, plugins } => Some(space_tabs_bar(&parts.frame, (space, *page, active_plugin.as_ref(), plugins), Width::of(page_room), window, cx)),
		_ => None,
	};
	let content = activity::content(&parts.frame, &parts.teacher, &parts.watched, &parts.activity_live, (parts.follow, room.hides()), window, cx);
	let page_bounds = parts.page_bounds.clone();
	let frame_pinch = parts.frame.clone();
	let frame_scroll = parts.frame.clone();
	let frame_clear_lit = parts.frame.clone();
	let (file_drawer, drawer_takes) = file_drawer_for(&parts, page_room, open, window, cx);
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
			frame_scroll.update(cx, |frame, cx| frame.scroll_page(event, cx));
		})
		.child(parts.page)
		.test_support()
		.into_any_element();
	let page_with_drawer = wrap_file_drawer(page_inner, file_drawer, drawer_takes);
	let page_column = v_flex().size_full().min_w_0().min_h_0().children(space_tabs).child(div().flex_1().min_h_0().w_full().child(page_with_drawer)).into_any_element();

	let (area, column) = match room {
		ActivityRoom::TakesPage => (activity::takes_page(page_column, content, open, parts.activity_changed, window, cx), None),
		ActivityRoom::Beside { .. } => {
			let contents = match parts.activity_changed {
				Some(changed) if open => moves.from + (1. - moves.from) * changed.at(moves.contents, moves.after, Travel::Tone, window, cx),
				_ => 1.,
			};
			(page_column, (shown > 0.).then(|| docked_activity(&parts.frame, content, (default_beside, beside, shown, contents), window, cx)))
		}
	};
	let slip = parts.follow_slip.as_ref().map(|slip| follow_slip::follow_slip(&parts.frame, slip, window, cx));
	let tokens = &cx.look().tokens;
	let main_canvas = v_flex()
		.id(reg_fills("panel", "fills the window height under the top bar"))
		.flex_1()
		.min_w_0()
		.h_full()
		.bg(tokens.surface.page)
		.overflow_hidden()
		.child(div().flex_1().min_h_0().w_full().child(area))
		.children(slip)
		.test_support();

	let body = h_flex().flex_1().min_h_0().w_full().child(main_canvas).children(column).child(right_strip);
	v_flex().relative().size_full().bg(tokens.surface.bar).child(bar).child(body).into_any_element()
}

/// Builds the optional space file-tree drawer and reports whether it takes over the whole page.
fn file_drawer_for(parts: &FrameParts, page_room: Pixels, activity_open: bool, window: &mut Window, cx: &mut App) -> (Option<AnyElement>, bool) {
	let drawer_takes = page_room < px(820.) || (activity_open && page_room < px(1100.));
	let drawer = quick_file_tree_drawer(
		DrawerSpec {
			frame: &parts.frame,
			drawer: &parts.file_tree,
			spaces: &parts.spaces,
			place: &parts.place,
			saved_width: parts.file_tree_width,
			takes_page: drawer_takes,
		},
		window,
		cx,
	);
	(drawer, drawer_takes)
}

/// Wraps the current page beside (or replaced by) the space file-tree drawer when open.
fn wrap_file_drawer(page: AnyElement, file_drawer: Option<AnyElement>, drawer_takes: bool) -> AnyElement {
	match file_drawer {
		Some(drawer) if drawer_takes => div().size_full().p(px(8.)).child(drawer).into_any_element(),
		Some(drawer) => h_flex().size_full().min_w_0().min_h_0().child(div().flex_1().min_w_0().h_full().child(page)).child(div().h_full().p(px(8.)).pl(px(0.)).child(drawer)).into_any_element(),
		None => page,
	}
}

/// Activity docked beside the page directly left of the 28 px right-edge strip, with draggable
/// leading edge once open.
fn docked_activity(frame: &Entity<Frame>, content: AnyElement, (default_w, full, shown, contents): (Pixels, Pixels, f32, f32), window: &mut Window, cx: &mut App) -> AnyElement {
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
	let tokens = &cx.look().tokens;
	let panel = div()
		.id(reg("activity"))
		.size_full()
		.bg(tokens.surface.page)
		.border_l_1()
		.border_color(tokens.surface.border)
		.overflow_hidden()
		.child(body)
		.test_support();
	div().flex_none().w(full * shown).h_full().child(panel).into_any_element()
}

/// Space page tabs (`.lh-tabs` / `.lh-tab`): 17 px Literata words on a 2 px bottom line, with the
/// active tab underlined in the space's spot ink (`--lh-spot`), inside `.lh-page` width/padding.
fn space_tabs_bar(
	frame: &Entity<Frame>,
	(space, page, active_plugin, plugins): (&Space, Option<SpacePage>, Option<&SharedString>, &[ShownPlugin]),
	width: Width,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let spot = tokens.spot(Some(space.color_index));
	let side = tokens.space.page_side.at(width);
	let mut tabs: Vec<AnyElement> = SpacePage::ALL
		.iter()
		.map(|&tab| {
			let thing = format!("tab-{}", tab.name().to_lowercase());
			let picked = page == Some(tab);
			let words = Words::new(tab.name(), Role::Section, if picked { tokens.text.one } else { tokens.text.two }).named("head", &thing);
			let place = Place::Space { id: space.id.clone(), page: tab };
			Key::new(ctl("head", &thing), KeyKind::Flat)
				.h(px(44.))
				.px(px(14.))
				.corner(px(0.))
				.border_b_2()
				.border_color(if picked { spot } else { tokens.surface.page.opacity(0.) })
				.child(words)
				.on_click(go_to(frame, place, window))
				.into_any_element()
		})
		.collect();
	for (idx, plugin) in plugins.iter().enumerate() {
		let thing = format!("tab-plugin-{idx}");
		let picked = active_plugin == Some(&plugin.id);
		let words = Words::new(plugin.label.clone(), Role::Section, if picked { tokens.text.one } else { tokens.text.two }).named("head", &thing);
		let place = Place::Plugin { space: space.id.clone(), plugin: plugin.id.clone() };
		tabs.push(
			Key::new(ctl("head", &thing), KeyKind::Flat)
				.h(px(44.))
				.px(px(14.))
				.corner(px(0.))
				.border_b_2()
				.border_color(if picked { spot } else { tokens.surface.page.opacity(0.) })
				.child(words)
				.on_click(go_to(frame, place, window))
				.into_any_element(),
		);
	}
	let row = h_flex()
		.w_full()
		.max_w(tokens.size.page_max_w)
		.mx_auto()
		.gap(px(6.))
		.border_b_2()
		.border_color(tokens.surface.border)
		.children(tabs);
	div().id(reg("head")).w_full().flex_none().pt(px(12.)).px(side).child(row).test_support().into_any_element()
}
