//! Exact `v0.6.83` Top Bar (`reg:top-bar`): full-width bar-dark surface (`48 px` single line at
//! `>= 1100`, `96 px` two lines at `< 1100`) with `92 px` macOS traffic-lights gutter, flush
//! `48 px` tabs and words, sliding `.lh-lit-marker` (220 ms color & bounds glide with 110 ms ink
//! flip), scrollable space strip with 24 px Bayer dither masks, `160 ms` fade-in on page-specific
//! actions/zoom/crumb, `Files ⌘B`, `Noise`, `Menu`, and `DotGothic16` date & clock.

mod menus;
mod window_keys;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::ElementExt as _;
use gpui_kit::base::Interpolate as _;
use gpui_kit::base::Selectable;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Hsla, MouseButton, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, WindowControlArea, div, px};

use super::lesson_head::lesson_bar_crumb;
use super::mock::mock_bar_crumb;
use crate::frame::go_to;
use crate::kit::cheat_sheet::head::cheat_sheet_bar_crumb;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel::{self, DITHER_BAND, DitherEdge};
use crate::kit::popup;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head};
use crate::motion::Travel;
use crate::motion::fill::{MarkerGeometry, lit_marker_element};
use crate::motion::moment::Moment;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;
use window_keys::window_keys;
use menus::{PlusTabCfg, app_menu, file_tree_word, noise_word, page_actions, plus_tab, space_more_anchor, zoom_word};

/// Left gutter reserved for macOS traffic lights inside the 48 px top bar (`--lh-lights: 92px`).
#[cfg(target_os = "macos")]
const TRAFFIC_GUTTER: f32 = 92.;
#[cfg(not(target_os = "macos"))]
const TRAFFIC_GUTTER: f32 = 8.;

/// Inner height of flat bar words and navigation tabs inside each 48 px bar row (`y = 2..46`),
/// keeping keyboard focus rings (`-2 px`) strictly inside the window while the sliding
/// `.lh-lit-marker` spans the full 48 px row flush with the page edge.
pub(super) const WORD_H: f32 = 44.;
const TAB_H: f32 = 44.;
/// Delay before a newly lit tab flips its ink so text switches as the sliding block arrives.
const INK_FLIP_DELAY: Duration = Duration::from_millis(110);

/// Tracks the last seen key and when it changed so bar actions, zoom, crumb and tab ink animate.
struct KeyClock {
	key: SharedString,
	changed: Option<Moment>,
}

fn fade_on_change(slot_id: &str, key: SharedString, window: &mut Window, cx: &mut App) -> f32 {
	let clock = window.use_keyed_state(ElementId::Name(format!("bar-fade:{slot_id}").into()), cx, |_, _| KeyClock { key: key.clone(), changed: None });
	if clock.read(cx).key != key {
		clock.update(cx, |state, cx| {
			state.key = key;
			state.changed = Some(Moment::now(cx));
		});
	}
	match clock.read(cx).changed {
		Some(at) => at.at(cx.look().moves.arrive, Duration::ZERO, Travel::Tone, window, cx),
		None => 1.,
	}
}

/// A flat word as tall as the top bar (`barWord`): `on` renders as a solid block of bar ink with
/// bar-dark text; off renders bar ink with subtle hover.
pub(super) fn bar_word(page: &str, thing: &str, label: impl Into<SharedString>, on: bool, cx: &App) -> Key {
	let bar = cx.look().tokens.bar;
	let fg = if on { bar.fill } else { bar.ink };
	let mut key = Key::new(ctl(page, thing), KeyKind::Bar)
		.h(px(WORD_H))
		.px(px(10.))
		.corner(px(0.))
		.selected(on)
		.child(Words::new(label, Role::Ui, fg).named(page, thing));
	if on {
		key = key.fill(bar.ink);
	}
	key
}

fn bar_datetime(now_ms: i64) -> (SharedString, SharedString) {
	let dt = gs_base::time::local(now_ms);
	let date = format!("{:02}/{:02}/{:04}", dt.month(), dt.day(), dt.year());
	let clock = format!("{:02}:{:02}", dt.hour(), dt.minute());
	(date.into(), clock.into())
}

fn active_space_id(parts: &FrameParts) -> Option<&str> {
	match &parts.place {
		Place::Space { id, .. } | Place::Plugin { space: id, .. } | Place::Mock { space: id, .. } => Some(id.as_ref()),
		_ => match &parts.head {
			Head::Lesson { space: Some(s), .. } | Head::Mock { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Deadline(info) => info.space.as_ref().map(|s| s.id.as_ref()),
			Head::CheatSheet { space: Some(s), .. } => Some(s.id.as_ref()),
			_ => None,
		},
	}
}

fn place_fade_key(parts: &FrameParts) -> SharedString {
	match &parts.place {
		Place::Home => "home".into(),
		Place::Study => "study".into(),
		Place::Ask(_) => "ask".into(),
		Place::Settings => "settings".into(),
		Place::Space { id, page } => format!("space:{id}:{}", page.name()).into(),
		Place::Plugin { space, plugin } => format!("plugin:{space}:{plugin}").into(),
		Place::NoSpace(page) => format!("no-space:{}", page.name()).into(),
		Place::Deadline(id) => format!("deadline:{id}").into(),
		Place::CheatSheet(id) => format!("sheet:{id}").into(),
		Place::Mock { space, mock } => format!("mock:{space}:{mock}").into(),
		Place::SavedLesson(id) => format!("lesson:{id}").into(),
		Place::Gone(path) => format!("gone:{path}").into(),
	}
}

/// Draws the exact `v0.6.83` Top Bar (`48 px` single line at `>= 1100`, `96 px` two lines at `< 1100`).
pub(super) fn top_bar(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let two_lines = viewport < px(1100.);
	let compact = !two_lines && viewport < px(1280.);
	let (bar_bg, bar_ink, row_h, narrow_h) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.bar, tokens.surface.bar_ink, tokens.size.bar_h, tokens.size.bar_h_narrow)
	};

	let (date_str, clock_str) = bar_datetime(parts.now);
	let date_px = if compact { px(8.) } else { px(12.) };
	let date_el = drags(div())
		.flex_none()
		.h(px(WORD_H))
		.px(date_px)
		.flex()
		.items_center()
		.child(Words::new(date_str, Role::Count, bar_ink).named("top-bar", "date"));
	let clock_el = drags(div())
		.flex_none()
		.h(px(WORD_H))
		.px(date_px)
		.flex()
		.items_center()
		.child(Words::new(clock_str, Role::Count, bar_ink).named("top-bar", "clock"));

	let fade_key = place_fade_key(parts);
	let action_op = fade_on_change("actions", fade_key, window, cx);
	let nav_strip = nav_tabs(parts, two_lines || compact, action_op, window, cx);
	let actions = page_actions(parts, two_lines || compact, window, cx).map(|el| div().flex_none().h_full().flex().items_center().opacity(action_op).child(el));
	let zoom = zoom_word(parts, window, cx);
	let files = file_tree_word(parts, window, cx);
	let noise = noise_word(parts, window, cx);
	let menu = app_menu(parts, window, cx);
	let window_buttons = window_keys(window, cx);

	if two_lines {
		let line_one = h_flex()
			.w_full()
			.h(row_h)
			.items_center()
			.child(traffic_gutter())
			.child(date_el)
			.child(drag_spacer())
			.children(actions)
			.child(clock_el)
			.children(window_buttons);
		let line_two = h_flex()
			.w_full()
			.h(row_h)
			.px(px(2.))
			.items_center()
			.child(nav_strip)
			.children(zoom)
			.children(files)
			.children(noise)
			.child(menu);
		return v_flex()
			.id(reg("top-bar"))
			.w_full()
			.h(narrow_h)
			.flex_none()
			.bg(bar_bg)
			.child(line_one)
			.child(line_two)
			.test_support()
			.into_any_element();
	}

	h_flex()
		.id(reg("top-bar"))
		.w_full()
		.h(row_h)
		.flex_none()
		.items_center()
		.bg(bar_bg)
		.child(traffic_gutter())
		.child(date_el)
		.child(nav_strip)
		.children(actions)
		.children(zoom)
		.children(files)
		.children(noise)
		.child(menu)
		.child(clock_el)
		.children(window_buttons)
		.test_support()
		.into_any_element()
}

/// The least a drag spacer keeps of the bar.
const SPACER_MIN: f32 = 4.;

fn drag_spacer() -> AnyElement {
	drags(div().flex_1().min_w(px(SPACER_MIN)).h_full()).into_any_element()
}

/// The space strip's width and the drag spacer's after it, as last drawn. Their sum is the room
/// the strip has whatever its tabs hold, since the spacer takes what the strip leaves.
#[derive(Clone, Copy, Default)]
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

/// A prepaint that keeps one of `room`'s widths and draws again when it changed.
fn measure_room(room: &Rc<Cell<StripRoom>>, field: fn(&mut StripRoom) -> &mut Pixels) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
	let room = room.clone();
	move |bounds, window, _| {
		let mut cur = room.get();
		if *field(&mut cur) != bounds.size.width {
			*field(&mut cur) = bounds.size.width;
			room.set(cur);
			window.refresh();
		}
	}
}

/// The space left for the window buttons, a part of the bar that moves the window.
fn traffic_gutter() -> AnyElement {
	drags(div().flex_none().w(px(TRAFFIC_GUTTER)).h_full()).into_any_element()
}

/// Makes a plain part of the bar move the window, as a title bar does: press and drag moves it,
/// and a double click does what the system's title bar double click does. Windows reads the
/// control area; the Mac and Linux never ask for it, so a press starts the move itself.
pub(super) fn drags(area: gpui_kit::Div) -> gpui_kit::Div {
	area.window_control_area(WindowControlArea::Drag).on_mouse_down(MouseButton::Left, |event, window, _| {
		if event.modifiers.modified() {
			return;
		}
		if event.click_count == 2 { window.titlebar_double_click() } else { window.start_window_move() }
	})
}

/// Computes the delayed ink flip color (`110 ms` delay) for the currently lit tab so text flips
/// cleanly as the sliding `.lh-lit-marker` arrives.
fn lit_ink_color(lit_key: SharedString, target_ink: Hsla, window: &mut Window, cx: &mut App) -> Hsla {
	let bar_ink = cx.look().tokens.bar.ink;
	let clock = window.use_keyed_state(ElementId::Name("bar-lit-ink".into()), cx, |_, _| KeyClock { key: lit_key.clone(), changed: None });
	if clock.read(cx).key != lit_key {
		clock.update(cx, |state, cx| {
			state.key = lit_key;
			state.changed = Some(Moment::now(cx));
		});
	}
	match clock.read(cx).changed {
		Some(at) => {
			let t = at.at(cx.look().moves.hover.enter, INK_FLIP_DELAY, Travel::Tone, window, cx);
			bar_ink.interpolate(&target_ink, t)
		}
		None => target_ink,
	}
}

/// `[Home] [Ask] [Space tabs…] [+] [drag spacer]` with one sliding `.lh-lit-marker` behind all
/// tabs and 24 px Bayer dither masks on clipped ends of the scrollable space strip.
fn nav_tabs(parts: &FrameParts, compact: bool, crumb_op: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let lit_space = active_space_id(parts);
	let home_lit = parts.place == Place::Home;
	let ask_lit = matches!(parts.place, Place::Ask(_));
	let plus_lit = lit_space.is_none() && matches!(parts.place, Place::Study | Place::NoSpace(_) | Place::SavedLesson(_) | Place::Deadline(_) | Place::CheatSheet(_));
	let any_lit = home_lit || ask_lit || lit_space.is_some() || plus_lit;

	let (marker_tone, lit_key, lit_target_ink) = {
		let tokens = &cx.look().tokens;
		if let Some(sp_id) = lit_space
			&& let Some(space) = parts.spaces.iter().find(|s| s.id.as_ref() == sp_id)
		{
			(tokens.spaces[space.color_index % tokens.spaces.len()].fill, SharedString::from(format!("space:{sp_id}")), tokens.text.on_space)
		} else if home_lit {
			(tokens.surface.page, SharedString::from("home"), tokens.text.one)
		} else if ask_lit {
			(tokens.surface.page, SharedString::from("ask"), tokens.text.one)
		} else if plus_lit {
			(tokens.surface.page, SharedString::from("plus"), tokens.text.one)
		} else {
			(tokens.surface.bar, SharedString::from("none"), tokens.bar.ink)
		}
	};
	let lit_ink = lit_ink_color(lit_key, lit_target_ink, window, cx);

	let geom = window.use_keyed_state(ElementId::Name("top-bar:marker-geom".into()), cx, |_, _| Rc::new(Cell::new(MarkerGeometry::default()))).read(cx).clone();
	let target_bounds = any_lit.then(|| geom.get().relative()).flatten();
	let has_marker = target_bounds.is_some();
	let marker = lit_marker_element("top-bar", target_bounds, marker_tone, window, cx);

	let tab_px = if compact { px(8.) } else { px(16.) };
	let home = wrap_lit_measure(
		home_lit,
		&geom,
		top_tab(("home", "Home"), (home_lit, has_marker), (lit_ink, tab_px), go_to(&parts.frame, Place::Home, window), cx),
	);
	let ask = wrap_lit_measure(
		ask_lit,
		&geom,
		top_tab(("ask", "Ask"), (ask_lit, has_marker), (lit_ink, tab_px), go_to(&parts.frame, Place::Ask(None), window), cx),
	);

	let room = window.use_keyed_state(ElementId::Name("top-bar:strip-room".into()), cx, |_, _| Rc::new(Cell::new(StripRoom::default()))).read(cx).clone();
	let lit_max = room.get().lit_max();
	let max_tab_w = if compact { px(96.) } else { px(240.) };
	let spaces: Vec<AnyElement> = parts
		.spaces
		.iter()
		.map(|space| {
			let lit = lit_space == Some(space.id.as_ref());
			let ink = if lit { lit_ink } else { cx.look().tokens.bar.ink };
			let cfg = SpaceTabCfg { lit, has_marker, ink, crumb_op, max_w: max_tab_w, lit_max, compact };
			wrap_lit_measure(lit, &geom, space_tab_render(parts, space, cfg, window, cx))
		})
		.collect();

	let spaces_strip = scrollable_spaces(spaces, &room, window, cx);
	let plus_cfg = PlusTabCfg { lit: plus_lit, has_marker, lit_ink, crumb_op, narrow: compact };
	let plus = wrap_lit_measure(plus_lit, &geom, plus_tab(parts, plus_cfg, window, cx));
	let host_geom = geom;
	h_flex()
		.relative()
		.flex_1()
		.h_full()
		.min_w_0()
		.items_center()
		.overflow_hidden()
		.on_prepaint(move |bounds, window, _| {
			let mut cur = host_geom.get();
			if cur.host_origin != Some(bounds.origin) || cur.host_width != bounds.size.width {
				cur.host_origin = Some(bounds.origin);
				cur.host_width = bounds.size.width;
				host_geom.set(cur);
				window.refresh();
			}
		})
		.children(marker)
		.child(home)
		.child(ask)
		.child(spaces_strip)
		.child(plus)
		.child(drags(div().flex_1().min_w(px(SPACER_MIN)).h_full()).on_prepaint(measure_room(&room, |r| &mut r.spacer)))
		.into_any_element()
}

fn wrap_lit_measure(lit: bool, geom: &Rc<Cell<MarkerGeometry>>, child: AnyElement) -> AnyElement {
	if !lit {
		return child;
	}
	let geom = geom.clone();
	div()
		.flex_none()
		.h_full()
		.flex()
		.items_center()
		.on_prepaint(move |bounds: Bounds<Pixels>, window, _| {
			let mut cur = geom.get();
			if cur.lit_bounds != Some(bounds) {
				cur.lit_bounds = Some(bounds);
				geom.set(cur);
				window.refresh();
			}
		})
		.child(child)
		.into_any_element()
}

/// Horizontally scrollable space-tabs container with 24 px ordered Bayer dither masks on clipped ends.
fn scrollable_spaces(spaces: Vec<AnyElement>, room: &Rc<Cell<StripRoom>>, window: &mut Window, cx: &mut App) -> AnyElement {
	let handle = window.use_keyed_state(ElementId::Name("top-bar:spaces-scroll".into()), cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let offset_x = f32::from(handle.offset().x);
	let max_x = f32::from(handle.max_offset().x);
	let cut_left = offset_x < -1.;
	let cut_right = max_x > 1. && (-offset_x) < (max_x - 1.);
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
		.flex_shrink(1.)
		.flex()
		.items_center()
		.on_prepaint(measure_room(room, |r| &mut r.strip))
		.child(scroller)
		.children(cut_left.then(|| div().absolute().top_0().bottom_0().left_0().w(px(DITHER_BAND)).child(pixel::dither_strip(DitherEdge::Left, bar_bg))))
		.children(cut_right.then(|| div().absolute().top_0().bottom_0().right_0().w(px(DITHER_BAND)).child(pixel::dither_strip(DitherEdge::Right, bar_bg))))
		.into_any_element()
}

fn top_tab(
	(thing, label): (&str, &'static str),
	(lit, has_marker): (bool, bool),
	(lit_ink, pad_x): (Hsla, Pixels),
	on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fg = if lit { lit_ink } else { tokens.bar.ink };
	let mut key = Key::new(ctl("nav", thing), KeyKind::Bar)
		.h(px(TAB_H))
		.px(pad_x)
		.corner(px(0.))
		.child(if lit { Words::new(label, Role::Ui, fg).named("nav", thing).medium() } else { Words::new(label, Role::Ui, fg).named("nav", thing) })
		.on_click(on_click);
	if lit && has_marker {
		key = key.slid(true);
	} else if lit {
		key = key.selected(true).fill(tokens.surface.page);
	}
	key.into_any_element()
}

struct SpaceTabCfg {
	lit: bool,
	has_marker: bool,
	ink: Hsla,
	crumb_op: f32,
	max_w: Pixels,
	/// The room the strip has, which the lit tab and its crumb never pass.
	lit_max: Option<Pixels>,
	compact: bool,
}

fn space_tab_render(parts: &FrameParts, space: &Space, cfg: SpaceTabCfg, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("space-{}", space.id);
	let menu_id = format!("space-more:{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let fill = tokens.spaces[space.color_index % tokens.spaces.len()].fill;
	let sq = if cfg.lit { square(space.color_index, cx).bg(cfg.ink) } else { square(space.color_index, cx) };
	let name = Words::new(space.name.clone(), Role::Ui, cfg.ink).named("nav", &thing).cut();
	let name = if cfg.lit { name.medium() } else { name };
	let work_tag = (!space.found.is_empty() && (!cfg.compact || cfg.lit)).then(|| {
		let count = format!("{} new", space.found.len());
		let (tag_bg, tag_fg) = if cfg.lit { (cfg.ink, fill) } else { (tokens.bar.highlight, tokens.bar.ink) };
		div()
			.relative()
			.flex_none()
			.h(px(22.))
			.px(px(6.))
			.flex()
			.items_center()
			.child(pixel::notched_backdrop(tag_bg, None))
			.child(Words::new(count, Role::Small, tag_fg).named("nav", &format!("work-{}", space.id)))
	});
	let pad_x = if cfg.compact { px(8.) } else { px(16.) };
	let mut tab = Key::new(ctl("nav", &thing), KeyKind::Bar)
		.h(px(TAB_H))
		.px(pad_x)
		.gap(px(8.))
		.corner(px(0.))
		.min_w_0()
		.flex_shrink(1.)
		.max_w(cfg.max_w)
		.child(sq)
		.child(div().min_w_0().flex_shrink(1.).flex().child(name))
		.children(work_tag)
		.on_click(go_to(&parts.frame, progress, window));
	if cfg.lit && cfg.has_marker {
		tab = tab.slid(true);
	} else if cfg.lit {
		tab = tab.selected(true).fill(fill);
	}
	let crumb = cfg.lit.then(|| active_crumb(parts, (cfg.ink, fill), cfg.crumb_op, cfg.compact, window, cx)).flatten();
	let more = space_more_anchor(&parts.frame, space, &menu_id, window, cx);
	let right_id = menu_id.clone();
	h_flex()
		// Only the lit tab carries a kit name, which the layout gate's rule 9 reads.
		.id(if cfg.lit { reg("lit-space") } else { ElementId::Name(format!("space-tab:{}", space.id).into()) })
		.h_full()
		.items_center()
		.when(cfg.lit && !cfg.has_marker, |el| el.bg(fill))
		// Never wider than the strip, so one lit tab and its crumb never make the strip scroll.
		.when(cfg.lit, |el| el.flex_none().when_some(cfg.lit_max, |el, max| el.max_w(max)))
		.when(!cfg.lit, |el| el.min_w_0().flex_shrink(1.).max_w(cfg.max_w))
		.on_mouse_down(MouseButton::Right, move |_, window, cx| {
			cx.stop_propagation();
			let _ = popup::open(&right_id, window, cx);
		})
		.child(tab)
		.children(crumb)
		.child(more)
		.test_support()
		.into_any_element()
}

fn active_crumb(parts: &FrameParts, (ink, block_bg): (Hsla, Hsla), opacity: f32, narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let inner = match &parts.head {
		Head::Lesson { lesson, .. } => Some(lesson_bar_crumb(lesson, (ink, block_bg), narrow, window, cx)),
		Head::Deadline(info) => Some(deadline_crumb(info, ink, narrow)),
		Head::CheatSheet { deadline_id, deadline_name, .. } => Some(cheat_sheet_bar_crumb(&parts.frame, deadline_id, deadline_name, (ink, block_bg), narrow, window)),
		Head::Mock { mock, .. } => Some(mock_bar_crumb(&parts.frame, mock, (ink, block_bg), narrow, window, cx)),
		Head::Named { title } if matches!(parts.place, Place::NoSpace(_) | Place::Study) => {
			Some(div().max_w(px(160.)).min_w_0().pr(px(10.)).child(Words::new(title.clone(), Role::Ui, ink).named("head", "where").medium().cut()).into_any_element())
		}
		_ => None,
	}?;
	Some(
		h_flex()
			.min_w_0()
			// The crumb gives way before the space's own name does.
			.flex_shrink(9999.)
			.items_center()
			// Compact, the crumb keeps closer to its tab, so the bar's words still fit.
			.gap(px(if narrow { 4. } else { 16. }))
			.pr(px(if narrow { 8. } else { 16. }))
			.opacity(opacity)
			.child(Words::new("›", Role::Ui, ink).named("top-bar", "crumb-sep"))
			.child(inner)
			.into_any_element(),
	)
}

fn deadline_crumb(info: &DeadlineHead, ink: Hsla, narrow: bool) -> AnyElement {
	div()
		.max_w(px(if narrow { 130. } else { 480. }))
		.min_w_0()
		.child(Words::new(info.title.clone(), Role::Ui, ink).named("head", "where").medium().cut())
		.into_any_element()
}
