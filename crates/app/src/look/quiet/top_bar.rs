//! Top Bar (`reg:top-bar`): full-width bar-dark surface (`48..=56 px` single line by default,
//! wrapping onto two lines only when narrow `< 860` with multi-word page actions), with `92 px`
//! macOS traffic-lights gutter, leading left-column toggle, flush tabs and words, sliding active
//! tab marker (220 ms color & bounds glide with progress-synced tab ink), scrollable space strip
//! with 24 px Bayer dither masks, `160 ms` fade-in on page-specific actions/zoom/crumb, active
//! space `⋮` trigger, `Graph ⌘G`, `Find ⌘F`, trailing right-column toggle, active `Noise`, and `Menu`.

mod menus;
mod tabs;
mod window_keys;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::base::Selectable;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::go_to;
use crate::frame::window::drags;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::one_window::TWO_COL_AT;
use crate::kit::popup::{self, Bar};
use crate::kit::scroll_edges::edge_fades;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{BarPage, FrameParts, Head};
use crate::look::tokens::BAR_TWO_LINE_AT;
use crate::motion::Travel;
use crate::motion::fill::{LitMarkerSpec, MarkerGeometry, lit_marker_element};
use crate::motion::moment::Moment;
use crate::pages::{Place, SpacePage};
use menus::{app_menu, left_column_toggle, noise_word, page_actions, plus_tab, right_column_toggle, zoom_word};
use tabs::{SpaceTabCfg, TabBoundsMap, TabInkTransition, TabMeasure, active_crumb, resolve_marker_bounds, space_tab_render, sync_tab_clock, top_tab};
use window_keys::window_keys;

/// Left gutter reserved for macOS traffic lights inside the 48 px top bar (`--lh-lights: 92px`).
#[cfg(target_os = "macos")]
const TRAFFIC_GUTTER: f32 = 92.;
#[cfg(not(target_os = "macos"))]
const TRAFFIC_GUTTER: f32 = 8.;

/// Tracks the last seen key and when it changed so bar actions and crumb animate.
struct KeyClock {
	key: SharedString,
	changed: Option<Moment>,
}

/// Minimum opacity on frame 0 when the top bar's action set or crumb changes so controls never
/// blank out completely during route switches.
const ACTION_FADE_FLOOR: f32 = 0.72;

fn fade_on_change(slot_id: &str, key: SharedString, window: &mut Window, cx: &mut App) -> f32 {
	let clock = window.use_keyed_state(ElementId::Name(format!("bar-fade:{slot_id}").into()), cx, |_, _| KeyClock { key: key.clone(), changed: None });
	if clock.read(cx).key != key {
		clock.update(cx, |state, cx| {
			state.key = key;
			state.changed = Some(Moment::now(cx));
		});
	}
	match clock.read(cx).changed {
		Some(at) => {
			let t = at.at(cx.look().moves.arrive, Duration::ZERO, Travel::Tone, window, cx);
			ACTION_FADE_FLOOR + (1. - ACTION_FADE_FLOOR) * t
		}
		None => 1.,
	}
}

/// A flat word as tall as the top bar: `on` renders with a calm tonal active fill in the bar's
/// ink; off renders bar ink with subtle hover.
pub(super) fn bar_word(page: &str, thing: &str, label: impl Into<SharedString>, on: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let mut key = Key::new(ctl(page, thing), KeyKind::Bar)
		.h(tokens.size.bar_word_h())
		.px(px(10.))
		.corner(px(0.))
		.selected(on)
		.child(Words::new(label, Role::Ui, bar.ink).fixed().named(page, thing));
	if on {
		key = key.fill(bar.active);
	}
	key
}

fn active_space_id(parts: &FrameParts) -> Option<&str> {
	match &parts.place {
		Place::Space { id, .. } | Place::Plugin { space: id, .. } | Place::Mock { space: id, .. } => Some(id.as_ref()),
		_ => match &parts.head {
			Head::Lesson { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Mock { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Deadline(info) => info.space.as_ref().map(|s| s.id.as_ref()),
			Head::CheatSheet { space: Some(s), .. } => Some(s.id.as_ref()),
			_ => None,
		},
	}
}

/// Keys right-side top-bar actions by action-set kind (not space/lesson IDs) so switching between
/// spaces or lessons with the same actions keeps them continuously visible at full opacity.
fn action_fade_key(parts: &FrameParts) -> SharedString {
	match &parts.head {
		Head::Home | Head::Lesson { space: None, .. } => "home".into(),
		Head::Space { page: Some(SpacePage::Progress), .. } | Head::Lesson { space: Some(_), .. } => "space-progress".into(),
		Head::Space { page: Some(SpacePage::Graph), .. } => "space-graph".into(),
		Head::Space { .. } => "space-other".into(),
		Head::Mock { .. } => "mock".into(),
		Head::Deadline(_) => "deadline".into(),
		Head::CheatSheet { .. } => "sheet".into(),
		Head::Named => "named".into(),
	}
}

fn crumb_fade_key(parts: &FrameParts) -> SharedString {
	match &parts.place {
		Place::SavedLesson(id) => format!("lesson:{id}").into(),
		Place::Deadline(id) => format!("deadline:{id}").into(),
		Place::CheatSheet(id) => format!("sheet:{id}").into(),
		Place::Mock { space, mock } => format!("mock:{space}:{mock}").into(),
		_ => "none".into(),
	}
}

/// Whether the top bar wraps onto two lines for `(viewport, head, bar_page)`: single line at
/// `>= BAR_TWO_LINE_AT`, and single line below it unless the active page crowds the bar with
/// multi-word actions (or an open Graph Find field).
pub(crate) fn top_bar_is_two_lines(viewport: Pixels, head: &Head, bar_page: Option<&BarPage>, cx: &App) -> bool {
	if viewport >= px(BAR_TWO_LINE_AT) {
		return false;
	}
	match head {
		Head::Lesson { lesson, plugins, .. } => {
			let state = lesson.read(cx);
			state.find.is_some()
				|| state.panels.has_documents()
				|| state.panels.has_sheets()
				|| plugins.as_ref().is_some_and(|p| p.read(cx).plugins().and_then(|listed| listed.as_ref().ok()).is_some_and(|list| !list.is_empty()))
		}
		Head::CheatSheet { .. } | Head::Mock { .. } | Head::Deadline(_) | Head::Space { page: None, .. } => true,
		Head::Space { page: Some(SpacePage::Graph), .. } | Head::Named => {
			matches!(bar_page, Some(BarPage::Graph(g)) if g.read(cx).find_open)
		}
		_ => false,
	}
}

/// Draws the Top Bar (`48..=56 px` single line by default, two lines only when narrow `< 860` and
/// crowded with multi-word page actions).
pub(super) fn top_bar(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let narrow = viewport < px(BAR_TWO_LINE_AT);
	let two_lines = parts.top_bar_two_lines;
	let compact = !two_lines && viewport < px(1080.);
	let (bar_bg, row_h, narrow_h) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.bar, tokens.size.bar_h, tokens.size.bar_h_narrow)
	};

	let action_op = fade_on_change("actions", action_fade_key(parts), window, cx);
	let crumb_op = fade_on_change("crumb", crumb_fade_key(parts), window, cx);
	let left_toggle = left_column_toggle(parts, narrow || compact, two_lines, cx);
	let nav_strip = nav_tabs(parts, (narrow || compact, two_lines), crumb_op, window, cx);
	let actions = page_actions(parts, narrow || compact, window, cx).map(|el| div().flex_none().h_full().flex().items_center().opacity(action_op).child(el));
	let zoom = zoom_word(parts, window, cx);
	let right_toggle = right_column_toggle(parts, narrow || compact, cx);
	let noise = noise_word(parts, narrow || compact, window, cx);
	let menu = app_menu(parts, narrow || compact, window, cx);
	let window_buttons = window_keys(window, cx);

	if two_lines {
		// Each line is a bar of its own to the pop-ups, so a page word's menu hangs from its line
		// and covers the tabs while it is open. Keep `window_buttons` outside the drag band so
		// Windows hit-testing sees their Min/Max/Close areas first.
		let (upper, lower) = (popup::bar_span(Bar::TopUpper, window, cx), popup::bar_span(Bar::TopLower, window, cx));
		let upper_band = drags(h_flex())
			.flex_1()
			.min_w_0()
			.h_full()
			.when(window_buttons.is_none(), |el| el.pr(px(4.)))
			.items_center()
			.child(traffic_gutter())
			.children(left_toggle)
			.child(drag_spacer())
			.children(actions);
		let line_one = h_flex()
			.id(reg(Bar::TopUpper.name()))
			.w_full()
			.h(row_h)
			.items_center()
			.child(upper_band)
			.children(window_buttons)
			.on_prepaint(move |bounds, _, _| upper.set(Some((bounds.top(), bounds.bottom()))))
			.test_support();
		let line_two = drags(h_flex())
			.id(reg(Bar::TopLower.name()))
			.w_full()
			.h(row_h)
			.px(px(2.))
			.items_center()
			.child(nav_strip)
			.children(zoom)
			.children(noise)
			.child(menu)
			.on_prepaint(move |bounds, _, _| lower.set(Some((bounds.top(), bounds.bottom()))))
			.test_support();
		return v_flex()
			.id(reg(Bar::Top.name()))
			.w_full()
			.h(narrow_h)
			.flex_none()
			.bg(bar_bg)
			.child(line_one)
			.child(line_two)
			.test_support()
			.into_any_element();
	}

	let span = popup::bar_span(Bar::Top, window, cx);
	let band = drags(h_flex())
		.flex_1()
		.min_w_0()
		.h_full()
		.when(window_buttons.is_none(), |el| el.pr(px(4.)))
		.items_center()
		.child(traffic_gutter())
		.children(left_toggle)
		.child(nav_strip)
		.children(zoom)
		.children(actions)
		.children(right_toggle)
		.children(noise)
		.child(menu);
	h_flex()
		.id(reg(Bar::Top.name()))
		.w_full()
		.h(row_h)
		.flex_none()
		.items_center()
		.bg(bar_bg)
		.child(band)
		.children(window_buttons)
		.on_prepaint(move |bounds, _, _| span.set(Some((bounds.top(), bounds.bottom()))))
		.test_support()
		.into_any_element()
}

/// The least a drag spacer keeps of the bar.
const SPACER_MIN: f32 = 4.;

fn drag_spacer() -> gpui_kit::Div {
	div().flex_1().min_w(px(SPACER_MIN)).h_full()
}

/// The space strip's width and the drag spacer's after it, as last drawn. Their sum is the room
/// the strip has whatever its tabs hold, since the spacer takes what the strip leaves.
#[derive(Clone, Copy, Default, PartialEq)]
struct StripRoom {
	strip: Pixels,
	spacer: Pixels,
}

impl StripRoom {
	/// The widest the lit tab may be: unknown until both have been drawn once.
	fn lit_max(self) -> Option<Pixels> {
		(self.strip > px(0.)).then(|| self.strip + self.spacer - px(SPACER_MIN))
	}
}

/// A prepaint that keeps what `keep` takes of the drawn bounds in `cell`, and draws again when
/// that changed, since the next frame lays out with it.
fn measure<T: Copy + PartialEq + 'static>(cell: &Rc<Cell<T>>, keep: impl Fn(&mut T, Bounds<Pixels>) + 'static) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
	let cell = cell.clone();
	move |bounds, window, _| {
		let mut next = cell.get();
		keep(&mut next, bounds);
		if next != cell.get() {
			cell.set(next);
			crate::motion::redraw_next_frame(window);
		}
	}
}

/// The space left for the window buttons inside the bar's drag band.
fn traffic_gutter() -> AnyElement {
	div().flex_none().w(px(TRAFFIC_GUTTER)).h_full().into_any_element()
}

fn lit_marker_target(parts: &FrameParts, lit_space: Option<&str>, home_lit: bool, cx: &App) -> (gpui_kit::Hsla, SharedString, gpui_kit::Hsla) {
	let tokens = &cx.look().tokens;
	if let Some(sp_id) = lit_space
		&& let Some(space) = parts.spaces.iter().find(|s| s.id.as_ref() == sp_id)
	{
		(tokens.spaces[space.color_index % tokens.spaces.len()].fill, SharedString::from(format!("space:{sp_id}")), tokens.text.on_space)
	} else if home_lit {
		(tokens.surface.page, SharedString::from("home"), tokens.text.one)
	} else {
		(tokens.surface.bar, SharedString::from("none"), tokens.bar.ink)
	}
}

fn nav_home_tab(
	parts: &FrameParts,
	(home_lit, home_has_crumb, has_marker): (bool, bool, bool),
	(home_ink, tab_px, crumb_op): (gpui_kit::Hsla, Pixels, f32),
	(compact, show_lesson_crumb): (bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	if home_has_crumb {
		let page_bg = cx.look().tokens.surface.page;
		let tab = top_tab(("home", "Home"), (true, has_marker, true), (home_ink, tab_px), go_to(&parts.frame, Place::Home, window), cx);
		let crumb = active_crumb(parts, (home_ink, page_bg), crumb_op, (compact, show_lesson_crumb), window, cx);
		return h_flex()
			.h_full()
			.items_center()
			.w_full()
			.min_w_0()
			.flex_shrink(1.)
			.when(!has_marker, |el| el.bg(page_bg))
			.child(tab)
			.children(crumb)
			.into_any_element();
	}
	top_tab(("home", "Home"), (home_lit, has_marker, false), (home_ink, tab_px), go_to(&parts.frame, Place::Home, window), cx)
}

/// `[Home] [Space tabs…] [+] [drag spacer]` with one sliding `.lh-lit-marker` behind all tabs
/// and 24 px Bayer dither masks on clipped ends of the scrollable space strip.
fn nav_tabs(parts: &FrameParts, (compact, two_lines): (bool, bool), crumb_op: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let show_lesson_crumb = viewport < px(TWO_COL_AT);
	let lit_space = active_space_id(parts);
	let unspaced_lesson = lit_space.is_none() && matches!(parts.place, Place::SavedLesson(_));
	let home_lit = parts.place == Place::Home || unspaced_lesson;
	let any_lit = home_lit || lit_space.is_some();

	let (marker_tone, lit_key, lit_target_ink) = lit_marker_target(parts, lit_space, home_lit, cx);
	let home_has_crumb = unspaced_lesson && show_lesson_crumb && matches!(parts.head, Head::Lesson { .. });
	let space_has_crumb = lit_space.is_some()
		&& match &parts.head {
			Head::Lesson { .. } => show_lesson_crumb,
			Head::Deadline(_) | Head::CheatSheet { .. } | Head::Mock { .. } => true,
			_ => false,
		};
	let has_session_crumb = home_has_crumb || (lit_space.is_some() && show_lesson_crumb && matches!(parts.head, Head::Lesson { .. }));
	let lit_will_have_more = lit_space.is_some() && !space_has_crumb;

	let (switched, ink_clock) = sync_tab_clock(lit_key.clone(), lit_target_ink, window, cx);
	let tab_bounds = window.use_keyed_state(ElementId::Name("top-bar:tab-bounds".into()), cx, |_, _| Rc::new(RefCell::new(HashMap::<SharedString, TabMeasure>::new()))).read(cx).clone();
	let geom = window.use_keyed_state(ElementId::Name("top-bar:marker-geom".into()), cx, |_, _| Rc::new(Cell::new(MarkerGeometry::default()))).read(cx).clone();
	let depart_from = resolve_marker_bounds((any_lit, switched, lit_will_have_more), &lit_key, ink_clock.prev_key.as_ref(), &geom, &tab_bounds);
	let target_bounds = any_lit.then(|| geom.get().relative()).flatten();
	let has_marker = target_bounds.is_some();
	let marker_out = lit_marker_element("top-bar", LitMarkerSpec { key: lit_key, target: target_bounds, depart_from, tone: marker_tone }, window, cx);
	let tab_ink = TabInkTransition::from_progress(ink_clock, marker_out.progress, cx);

	let tab_px = if compact { px(8.) } else { px(16.) };
	let home_min_w = home_has_crumb.then(|| if compact { px(116.) } else { px(180.) });
	let (home_ink, _) = tab_ink.for_tab("home");
	let home_el = nav_home_tab(parts, (home_lit, home_has_crumb, has_marker), (home_ink, tab_px, crumb_op), (compact, show_lesson_crumb), window, cx);
	let home = wrap_lit_measure(SharedString::from("home"), (home_lit, false), home_has_crumb, home_min_w, (&geom, &tab_bounds), home_el);

	let room = window.use_keyed_state(ElementId::Name("top-bar:strip-room".into()), cx, |_, _| Rc::new(Cell::new(StripRoom::default()))).read(cx).clone();
	let lit_max = room.get().lit_max();
	let more_op = tab_ink.more_opacity();
	let spaces: Vec<AnyElement> = parts
		.spaces
		.iter()
		.map(|space| {
			let tab_key = SharedString::from(format!("space:{}", space.id));
			let lit = lit_space == Some(space.id.as_ref());
			let has_more = (lit && !space_has_crumb) || popup::is_shown(&format!("space-more:{}", space.id), cx);
			let (ink, covered) = tab_ink.for_tab(tab_key.as_ref());
			let max_w = if compact && has_session_crumb {
				if lit { px(180.) } else { px(132.) }
			} else if compact {
				if lit { px(200.) } else { px(160.) }
			} else {
				px(460.)
			};
			let square_only = !lit && ((two_lines && parts.spaces.len() > 3) || (viewport <= px(720.) && parts.spaces.len() >= 3));
			let unlit_min = (!lit && !square_only).then(|| px(if compact { 88. } else { 96. }));
			let cfg = SpaceTabCfg {
				lit,
				has_marker,
				ink,
				covered,
				more_op,
				crumb_op,
				max_w,
				min_w: unlit_min,
				lit_max,
				compact,
				square_only,
				quiet_tags: has_session_crumb,
				show_lesson_crumb,
			};
			wrap_lit_measure(tab_key, (lit, has_more), !lit && !square_only, unlit_min, (&geom, &tab_bounds), space_tab_render(parts, space, cfg, window, cx))
		})
		.collect();

	let spaces_strip = scrollable_spaces(spaces, &room, window, cx);
	let plus = plus_tab(parts, window, cx);
	let host_geom = geom;
	h_flex()
		.relative()
		.flex_1()
		.h_full()
		.min_w_0()
		.items_center()
		.overflow_hidden()
		.on_prepaint(measure(&host_geom, |geom, bounds| {
			geom.host_origin = Some(bounds.origin);
			geom.host_width = bounds.size.width;
		}))
		.children(marker_out.element)
		.child(home)
		.child(spaces_strip)
		.child(plus)
		.child(drag_spacer().on_prepaint(measure(&room, |room, bounds| room.spacer = bounds.size.width)))
		.into_any_element()
}

/// Keeps every tab's ancestor element-ID path identical across lit/unlit switches so switching
/// tabs never resets the tab Key's pointer state, keyboard focus, or hover fill transition, and
/// records every tab's bounds so frame 0 of any switch targets the incoming tab immediately.
fn wrap_lit_measure(
	key: SharedString,
	(lit, has_more): (bool, bool),
	shrinkable: bool,
	min_w: Option<Pixels>,
	(geom, tab_bounds): (&Rc<Cell<MarkerGeometry>>, &TabBoundsMap),
	child: AnyElement,
) -> AnyElement {
	let mut holder = div().relative().h_full().flex().items_center().child(child);
	holder = if !shrinkable {
		holder.flex_none()
	} else if let Some(min_w) = min_w {
		// Lit tab with a session crumb keeps its title legible while unlit spaces compress first.
		holder.min_w(min_w).flex_shrink(1.)
	} else {
		holder.min_w_0().flex_shrink(1.)
	};
	let tab_bounds = tab_bounds.clone();
	let geom = geom.clone();
	holder = holder.on_prepaint(move |bounds, window, _| {
		let mut map = tab_bounds.borrow_mut();
		let prev = map.insert(key.clone(), TabMeasure { bounds, has_more });
		if lit && geom.get().lit_bounds != Some(bounds) {
			let mut next = geom.get();
			next.lit_bounds = Some(bounds);
			geom.set(next);
			if prev.map(|m| m.bounds) != Some(bounds) {
				crate::motion::redraw_next_frame(window);
			}
		}
	});
	if lit {
		holder = holder
			// Zero-height sibling carrying the lit tab's horizontal span for layout rule 9
			// without wrapping the tab Key in a conditional element ID.
			.child(div().id(reg("lit-tab")).absolute().top_0().left_0().right_0().h(px(0.)).test_support());
	}
	holder.into_any_element()
}

/// Horizontally scrollable space-tabs container with 24 px ordered Bayer dither masks on clipped ends.
fn scrollable_spaces(spaces: Vec<AnyElement>, room: &Rc<Cell<StripRoom>>, window: &mut Window, cx: &mut App) -> AnyElement {
	let handle = window.use_keyed_state(ElementId::Name("top-bar:spaces-scroll".into()), cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let bar_bg = cx.look().tokens.surface.bar;
	let scroller = h_flex()
		.id(reg("space-strip"))
		.h_full()
		.min_w_0()
		.flex_shrink(1.)
		.overflow_x_scroll()
		.track_scroll(&handle)
		.items_center()
		.children(spaces)
		.test_support();
	div()
		.relative()
		.h_full()
		.min_w_0()
		.flex_shrink(3.)
		.flex()
		.items_center()
		.on_prepaint(measure(room, |room, bounds| room.strip = bounds.size.width))
		.child(scroller)
		.child(edge_fades(&handle, bar_bg))
		.into_any_element()
}
