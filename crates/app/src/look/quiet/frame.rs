//! Quiet's frame: the sidebar on the window's own tone, the content panel with its head inset from
//! the window's other edges, and Activity as a second inset panel beside it, or in the page's
//! place where the page would keep too little. At a narrow window the sidebar is hidden, and the
//! head's sidebar key slides it in over the page, which dims.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{ElementExt as _, Selectable as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, MouseButton, PinchEvent, Pixels, ScrollEvent, SharedString, TestSupportExt as _, Window, div, px, relative};

use super::lesson_head::lesson_head;
use super::mock::mock_head;
use super::sidebar::{doing_dot, sidebar};
use crate::derive::studied::Studied;
use crate::frame::{Frame, act, go_to};
use crate::kit::cheat_sheet::head::{SheetHeadProps, cheat_sheet_head};
use crate::kit::files_tab::drawer::{DrawerSpec, quick_file_tree_drawer};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{dot, square};
use crate::kit::pane::{PaneBounds, PaneSpec, resizable_pane};
use crate::kit::words::{Role, Words};
use crate::kit::{activity, ctl, follow_slip, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head, Width};
use crate::magnifier;
use crate::motion::{self, Travel, fill};
use crate::pages::activity::ActivityRoom;
use crate::pages::{Place, SpacePage};
use crate::records::plugins_runtime::ShownPlugin;
use crate::records::spaces::Space;

/// The head's room on its left for the window buttons, when the sidebar is hidden and the head is
/// the window's top.
const BUTTONS_ROOM: f32 = 78.;

#[cfg(target_os = "macos")]
pub(crate) fn traffic_lights() -> gpui_kit::Point<Pixels> {
	gpui_kit::point(px(16.), px(16.))
}

/// The page's width without Activity: the window less the docked sidebar and the inset at the
/// right, and at the left too where no sidebar is docked.
fn page_without_activity(window: Pixels, nav: Option<Pixels>, inset: Pixels) -> Pixels {
	match nav {
		Some(nav) => window - nav - inset,
		None => window - inset * 2.,
	}
}

pub(crate) fn frame(parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let width = Width::of(viewport);
	let (nav, inset, default_beside, beside, over, dim) = {
		let tokens = &cx.look().tokens;
		(
			tokens.size.nav.at(width),
			tokens.space.inset.at(width),
			tokens.size.activity,
			parts.activity_width.map(px).unwrap_or(tokens.size.activity),
			tokens.size.nav_over,
			tokens.surface.dim,
		)
	};
	let room = ActivityRoom::of(page_without_activity(viewport, nav, inset), beside, inset);
	let (moves, slide) = (cx.look().moves.activity, cx.look().moves.slide);
	// Read on every frame, so each value is at rest where it is and travels on its next change.
	let open = parts.activity.is_open();
	let (shown, slid, dimmed) = window.with_element_namespace("frame", |window| {
		let share = |on: bool| if on { 1. } else { 0. };
		let shown = motion::to("activity", share(open), moves.width, Travel::Place, window, cx);
		(shown, motion::to("slide", share(parts.nav_out), slide, Travel::Place, window, cx), motion::to("dim", share(parts.nav_out), slide, Travel::Tone, window, cx))
	});
	let docked = nav.map(|nav| sidebar(&parts, nav, window, cx));
	let overlay = (nav.is_none() && (slid > 0. || dimmed > 0.)).then(|| {
		let shade = div().id("dim").absolute().inset_0().bg(dim.opacity(dimmed)).occlude().on_click(act(&parts.frame, window, |frame, cx| frame.slide_nav(false, cx))).test_support();
		let side = div().absolute().top_0().bottom_0().left(-over * (1. - slid)).w(over).child(sidebar(&parts, over, window, cx));
		[shade.into_any_element(), side.into_any_element()]
	});
	let head = head(&parts, width, nav.is_none(), window, cx);
	let content = activity::content(&parts.frame, &parts.teacher, &parts.watched, &parts.activity_live, (parts.follow, room.hides()), window, cx);
	let page_bounds = parts.page_bounds.clone();
	let frame_pinch = parts.frame.clone();
	let frame_scroll = parts.frame.clone();
	let frame_clear_lit = parts.frame.clone();
	let page_room = page_without_activity(viewport, nav, inset);
	let (file_drawer, drawer_takes) = file_drawer_for(&parts, page_room, open, window, cx);
	let page = div()
		.id(reg_fills("page", "fills the panel height"))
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
	let page_with_drawer = wrap_file_drawer(page, file_drawer, drawer_takes);
	let (area, column) = match room {
		ActivityRoom::TakesPage => (activity::takes_page(page_with_drawer, content, open, parts.activity_changed, window, cx), None),
		ActivityRoom::Beside { .. } => {
			// The contents fade in as it opens; closing, they go with its width.
			let contents = match parts.activity_changed {
				Some(changed) if open => moves.from + (1. - moves.from) * changed.at(moves.contents, moves.after, Travel::Tone, window, cx),
				_ => 1.,
			};
			(page_with_drawer, (shown > 0.).then(|| docked_activity(&parts.frame, content, (default_beside, beside, shown, inset, contents), window, cx)))
		}
	};
	let slip = parts.follow_slip.as_ref().map(|slip| follow_slip::follow_slip(&parts.frame, slip, window, cx));
	let tokens = &cx.look().tokens;
	let panel = v_flex()
		.id(reg_fills("panel", "fills the window height around the page"))
		.size_full()
		.min_w_0()
		.bg(tokens.surface.page)
		.rounded(tokens.radius.panel)
		.overflow_hidden()
		.child(head)
		.child(div().flex_1().min_h_0().child(area))
		.children(slip)
		.test_support();
	let left = if nav.is_some() { px(0.) } else { inset };
	h_flex()
		.relative()
		.size_full()
		.bg(tokens.surface.frame)
		.children(docked)
		.child(div().flex_1().min_w_0().h_full().pt(inset).pr(inset).pb(inset).pl(left).child(panel))
		.children(column)
		.children(overlay.into_iter().flatten())
		.into_any_element()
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

/// Activity docked at the right as a second panel, with the `shown` share of its width and of the
/// inset at its right, its contents at their full width and clipped while it opens or closes. Once
/// fully open, its leading edge is draggable and keyboard-resizable via `kit::pane`.
fn docked_activity(frame: &Entity<Frame>, content: AnyElement, (default_w, full, shown, inset, contents): (Pixels, Pixels, f32, Pixels, f32), window: &mut Window, cx: &mut App) -> AnyElement {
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
	let panel = div().id(reg("activity")).size_full().bg(tokens.surface.page).rounded(tokens.radius.panel).overflow_hidden().child(body).test_support();
	div().flex_none().w((full + inset) * shown).h_full().pt(inset).pr(inset * shown).pb(inset).child(panel).into_any_element()
}

/// Where you are, along the panel's top. With the sidebar hidden it starts after the window
/// buttons with the key that slides the sidebar in, and ends with the teacher's dot.
fn head(parts: &FrameParts, width: Width, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let content = {
		let tokens = &cx.look().tokens;
		match &parts.head {
			Head::Home { long, short, studied } => {
				let narrow = width == Width::Narrow;
				let date = Words::new(if narrow { short.clone() } else { long.clone() }, Role::Body, tokens.text.two).named("head", "where");
				h_flex().flex_1().min_w_0().child(date).child(div().flex_1()).children(studied.as_ref().map(|studied| studied_days(studied, narrow, cx))).into_any_element()
			}
			Head::Named { title } => Words::new(title.clone(), Role::Body, tokens.text.one).named("head", "where").cut().into_any_element(),
			Head::Lesson { space, lesson, plugins } => lesson_head(&parts.frame, (space.as_ref(), lesson, plugins.as_ref()), width, window, cx),
			Head::Mock { space, mock } => mock_head(&parts.frame, space.as_ref(), mock, width, window, cx),
			Head::Deadline(info) => deadline_head(&parts.frame, info, window, cx),
			Head::CheatSheet { deadline_id, deadline_name, can_export, printing, page } => cheat_sheet_head(
				&parts.frame,
				SheetHeadProps { deadline_id, deadline_name, can_export: *can_export, printing: *printing, page },
				window,
				cx,
			),
			Head::Space { space, page, active_plugin, plugins } => space_head(&parts.frame, space, *page, active_plugin.as_ref(), plugins, window, cx),
		}
	};
	let tokens = &cx.look().tokens;
	let sidebar_key = narrow.then(|| keys::icon("head", "sidebar", IconName::PanelLeft, "Sidebar", cx).selected(parts.nav_out).covered(parts.nav_out).on_click(act(&parts.frame, window, |frame, cx| frame.slide_nav(true, cx))));
	let zoom_key = (parts.magnifier_zoom > 1.).then(|| {
		let label = magnifier::zoom_label(parts.magnifier_zoom);
		Key::new(ctl("head", "zoom"), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(tokens.space.key_side)
			.tip("Back to 100%")
			.child(Words::new(label, Role::Ui, tokens.text.two).named("head", "zoom"))
			.on_click(act(&parts.frame, window, Frame::reset_magnifier))
	});
	let tree_open = parts.file_tree.read(cx).open;
	let tree_key = (!parts.spaces.is_empty()).then(|| {
		keys::icon("head", "file-tree", IconName::FolderOpen, "File Tree", cx)
			.selected(tree_open)
			.on_click(act(&parts.frame, window, Frame::toggle_file_tree))
	});
	let teacher = narrow.then(|| {
		let key = Key::new(ctl("head", "teacher"), KeyKind::Flat).size(tokens.size.bar_key).justify_center().tip(parts.teacher.clone()).selected(parts.activity.is_open());
		key.child(dot(doing_dot(&parts.doing, cx))).on_click(act(&parts.frame, window, Frame::toggle_activity))
	});
	h_flex()
		.id(reg("head"))
		.h(tokens.size.head)
		.flex_none()
		.min_w_0()
		.gap(px(8.))
		.pl(if narrow { px(BUTTONS_ROOM) } else { px(16.) })
		.pr(px(8.))
		.children(sidebar_key)
		.child(h_flex().flex_1().min_w_0().child(content))
		.children(zoom_key)
		.children(tree_key)
		.children(teacher)
		.test_support()
		.into_any_element()
}

/// The last seven days as squares, oldest at the left, lit on a day with an answer, and "4 of 7
/// days" beside them where there is room. Their tooltip says it in a sentence.
fn studied_days(studied: &Studied, narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (size, corner) = (tokens.size.day, tokens.radius.mark_key / 2.);
	let squares = studied.days.map(|lit| div().size(size).flex_none().rounded(corner).bg(if lit { tokens.text.two } else { tokens.surface.track }));
	let line = studied.line.clone();
	let days = h_flex().id(ctl("head", "studied")).h(tokens.size.bar_key).gap(px(3.)).children(squares).tooltip(move |window, cx| Tooltip::new(line.clone()).build(window, cx)).test_support();
	let count = (!narrow).then(|| Words::new(studied.count.clone(), Role::Ui, tokens.text.three).named("head", "studied-count"));
	h_flex().flex_none().gap(px(8.)).pr(px(8.)).child(days).children(count).into_any_element()
}

/// A space's square and name, its four built-in tabs plus enabled space plugin tabs under one
/// sliding fill, and at the right the Edit space key.
fn space_head(
	frame: &Entity<Frame>,
	space: &Space,
	page: Option<SpacePage>,
	active_plugin: Option<&SharedString>,
	plugins: &[ShownPlugin],
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let mut tabs: Vec<AnyElement> = SpacePage::ALL
		.iter()
		.map(|&tab| {
			let thing = format!("tab-{}", tab.name().to_lowercase());
			let picked = page == Some(tab);
			let words = Words::new(tab.name(), Role::Ui, if picked { tokens.text.one } else { tokens.text.two }).named("head", &thing);
			let place = Place::Space { id: space.id.clone(), page: tab };
			Key::new(ctl("head", &thing), KeyKind::Flat).slid(picked).h(tokens.size.bar_key).px(tokens.space.key_side).child(words).on_click(go_to(frame, place, window)).into_any_element()
		})
		.collect();
	for (idx, plugin) in plugins.iter().enumerate() {
		let thing = format!("tab-plugin-{idx}");
		let picked = active_plugin == Some(&plugin.id);
		let words = Words::new(plugin.label.clone(), Role::Ui, if picked { tokens.text.one } else { tokens.text.two }).named("head", &thing);
		let place = Place::Plugin { space: space.id.clone(), plugin: plugin.id.clone() };
		tabs.push(
			Key::new(ctl("head", &thing), KeyKind::Flat)
				.slid(picked)
				.h(tokens.size.bar_key)
				.px(tokens.space.key_side)
				.child(words)
				.on_click(go_to(frame, place, window))
				.into_any_element(),
		);
	}
	let name = h_flex().min_w_0().flex_shrink(1.).gap(px(8.)).child(square(space.color_index, cx)).child(Words::new(space.name.clone(), Role::Body, tokens.text.one).named("head", "where").cut());
	let edit_frame = frame.clone();
	let edit_id = space.id.clone();
	let edit = keys::icon("head", "edit-space", IconName::Pencil, "Edit space", cx)
		.on_click(move |_, window, cx| edit_frame.update(cx, |frame, cx| frame.open_edit_space(edit_id.clone(), window, cx)));
	let tone = tokens.surface.selected;
	let picked = page
		.and_then(|p| SpacePage::ALL.iter().position(|tab| *tab == p))
		.or_else(|| active_plugin.and_then(|id| plugins.iter().position(|p| &p.id == id).map(|i| SpacePage::ALL.len() + i)));
	let tabs = fill::sliding("tabs", h_flex().gap(px(2.)).children(tabs), picked, tone, window, cx);
	let left = h_flex().flex_1().min_w_0().gap(px(12.)).child(name).child(div().flex_none().child(tabs));
	h_flex().flex_1().min_w_0().gap(px(8.)).child(left).child(edit).into_any_element()
}

/// A deadline detail's crumb `<Space> › <Deadline>`, with Cheat sheet (for non-interviews) and
/// Edit deadline at the right.
fn deadline_head(frame: &Entity<Frame>, info: &DeadlineHead, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let crumb = info.space.as_ref().map(|sp| {
		let place = Place::Space { id: sp.id.clone(), page: SpacePage::Deadlines };
		h_flex()
			.min_w_0()
			.max_w(relative(0.32))
			.flex_shrink(1.)
			.items_center()
			.gap(px(6.))
			.child(
				Key::new(ctl("head", "deadline-space"), KeyKind::Flat)
					.flex_shrink(1.)
					.min_w_0()
					.h(tokens.size.bar_key)
					.px(px(6.))
					.gap(px(6.))
					.child(square(sp.color_index, cx))
					.child(Words::new(sp.name.clone(), Role::Ui, tokens.text.two).named("head", "deadline-space").cut())
					.on_click(go_to(frame, place, window)),
			)
			.child(Icon::new(IconName::ChevronRight).size(px(12.)).text_color(tokens.text.three))
	});
	let sheet_btn = (!info.is_interview).then(|| {
		keys::quiet("head", "deadline-sheet", "Cheat sheet", cx)
			.h(tokens.size.bar_key)
			.on_click(go_to(frame, Place::CheatSheet(info.deadline_id.clone()), window))
	});
	let d_edit = info.detail.clone();
	let edit_btn = keys::plain("head", "edit-deadline", "Edit deadline", cx)
		.h(tokens.size.bar_key)
		.on_click(move |_, window, cx| d_edit.update(cx, |d, cx| d.open_edit(window, cx)));
	h_flex()
		.flex_1()
		.min_w_0()
		.items_center()
		.gap(px(8.))
		.children(crumb)
		.child(div().flex_1().min_w_0().child(Words::new(info.title.clone(), Role::Body, tokens.text.one).named("head", "where").cut()))
		.children(sheet_btn)
		.child(edit_btn)
		.into_any_element()
}
