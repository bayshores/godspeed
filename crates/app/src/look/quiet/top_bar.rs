//! Top Bar (`reg:top-bar`): full-width bar-dark surface (`48..=56 px` single line at `>= 860`,
//! two lines at `< 860`) with `92 px` macOS traffic-lights gutter, flush tabs and words, sliding
//! active tab marker (220 ms color & bounds glide with 110 ms ink flip), scrollable space strip
//! with 24 px Bayer dither masks, `160 ms` fade-in on page-specific actions/zoom/crumb, active
//! space `More` trigger, `Files ⌘B`, `Graph ⌘G`, `Find ⌘F`, active `Noise` chip, and `Menu`.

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
use gpui_kit::{AnyElement, App, Bounds, ElementId, Hsla, MouseButton, Pixels, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::lesson_head::{lesson_bar_crumb, talk_bar_crumb};
use super::mock::mock_bar_crumb;
use crate::frame::go_to;
use crate::frame::window::drags;
use crate::kit::cheat_sheet::head::cheat_sheet_bar_crumb;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel;
use crate::kit::popup::{self, Bar};
use crate::kit::scroll_edges::edge_fades;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head};
use crate::look::tokens::BAR_TWO_LINE_AT;
use crate::motion::Travel;
use crate::motion::fill::{MarkerGeometry, lit_marker_element};
use crate::motion::moment::Moment;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;
use window_keys::window_keys;
use menus::{app_menu, file_tree_word, noise_word, page_actions, plus_tab, space_files_word, space_more_control, zoom_word};

/// Left gutter reserved for macOS traffic lights inside the 48 px top bar (`--lh-lights: 92px`).
#[cfg(target_os = "macos")]
const TRAFFIC_GUTTER: f32 = 92.;
#[cfg(not(target_os = "macos"))]
const TRAFFIC_GUTTER: f32 = 8.;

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

/// A flat word as tall as the top bar: `on` renders as a solid block of bar ink with
/// bar-dark text; off renders bar ink with subtle hover.
pub(super) fn bar_word(page: &str, thing: &str, label: impl Into<SharedString>, on: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let fg = if on { bar.fill } else { bar.ink };
	let mut key = Key::new(ctl(page, thing), KeyKind::Bar)
		.h(tokens.size.bar_word_h())
		.px(px(10.))
		.corner(px(0.))
		.selected(on)
		.child(Words::new(label, Role::Ui, fg).fixed().named(page, thing));
	if on {
		key = key.fill(bar.ink);
	}
	key
}

fn active_space_id(parts: &FrameParts) -> Option<&str> {
	match &parts.place {
		Place::Space { id, .. } | Place::Plugin { space: id, .. } | Place::Mock { space: id, .. } => Some(id.as_ref()),
		_ => match &parts.head {
			Head::Lesson { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Talk { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Mock { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Deadline(info) => info.space.as_ref().map(|s| s.id.as_ref()),
			Head::CheatSheet { space: Some(s), .. } => Some(s.id.as_ref()),
			_ => None,
		},
	}
}

fn place_fade_key(parts: &FrameParts) -> SharedString {
	match &parts.place {
		Place::Home => "home".into(),
		Place::Study(id) => format!("study:{id}").into(),
		Place::Settings => "settings".into(),
		Place::Space { id, page } => format!("space:{id}:{}", page.name()).into(),
		Place::Plugin { space, plugin } => format!("plugin:{space}:{plugin}").into(),
		Place::Graph => "graph".into(),
		Place::Deadline(id) => format!("deadline:{id}").into(),
		Place::CheatSheet(id) => format!("sheet:{id}").into(),
		Place::Mock { space, mock } => format!("mock:{space}:{mock}").into(),
		Place::SavedLesson(id) => format!("lesson:{id}").into(),
		Place::Gone(path) => format!("gone:{path}").into(),
	}
}

/// Draws the Top Bar (`48..=56 px` single line at `>= 860`, two lines at `< 860`).
pub(super) fn top_bar(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let two_lines = viewport < px(BAR_TWO_LINE_AT);
	let compact = !two_lines && viewport < px(1080.);
	let (bar_bg, row_h, narrow_h) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.bar, tokens.size.bar_h, tokens.size.bar_h_narrow)
	};

	let fade_key = place_fade_key(parts);
	let action_op = fade_on_change("actions", fade_key, window, cx);
	let nav_strip = nav_tabs(parts, (two_lines || compact, two_lines), action_op, window, cx);
	let actions = page_actions(parts, (two_lines || compact, two_lines), window, cx).map(|el| div().flex_none().h_full().flex().items_center().opacity(action_op).child(el));
	let zoom = zoom_word(parts, window, cx);
	let files = if two_lines {
		space_files_word(parts, true, cx).or_else(|| file_tree_word(parts, compact, cx))
	} else {
		file_tree_word(parts, compact, cx)
	};
	let noise = noise_word(parts, compact, window, cx);
	let menu = app_menu(parts, compact, window, cx);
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
			.children(files)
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

	let (first_action, second_action) = if matches!(parts.head, Head::Lesson { .. }) {
		(files, actions.map(IntoElement::into_any_element))
	} else {
		(actions.map(IntoElement::into_any_element), files)
	};
	let span = popup::bar_span(Bar::Top, window, cx);
	let band = drags(h_flex())
		.flex_1()
		.min_w_0()
		.h_full()
		.when(window_buttons.is_none(), |el| el.pr(px(4.)))
		.items_center()
		.child(traffic_gutter())
		.child(nav_strip)
		.children(zoom)
		.children(first_action)
		.children(second_action)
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

/// `[Home] [Space tabs…] [+] [drag spacer]` with one sliding `.lh-lit-marker` behind all tabs
/// and 24 px Bayer dither masks on clipped ends of the scrollable space strip.
fn nav_tabs(parts: &FrameParts, (compact, two_lines): (bool, bool), crumb_op: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let lit_space = active_space_id(parts);
	let home_lit = parts.place == Place::Home;
	let unspaced_crumb = lit_space.is_none() && matches!(parts.place, Place::Study(_) | Place::SavedLesson(_));
	let any_lit = home_lit || unspaced_crumb || lit_space.is_some();

	let (marker_tone, lit_key, lit_target_ink) = {
		let tokens = &cx.look().tokens;
		if let Some(sp_id) = lit_space
			&& let Some(space) = parts.spaces.iter().find(|s| s.id.as_ref() == sp_id)
		{
			(tokens.spaces[space.color_index % tokens.spaces.len()].fill, SharedString::from(format!("space:{sp_id}")), tokens.text.on_space)
		} else if home_lit || unspaced_crumb {
			(tokens.surface.page, SharedString::from("home"), tokens.text.one)
		} else {
			(tokens.surface.bar, SharedString::from("none"), tokens.bar.ink)
		}
	};
	let lit_ink = lit_ink_color(lit_key, lit_target_ink, window, cx);

	let geom = window.use_keyed_state(ElementId::Name("top-bar:marker-geom".into()), cx, |_, _| Rc::new(Cell::new(MarkerGeometry::default()))).read(cx).clone();
	if !any_lit && geom.get().lit_bounds.is_some() {
		let mut cleared = geom.get();
		cleared.lit_bounds = None;
		geom.set(cleared);
	}
	let target_bounds = any_lit.then(|| geom.get().relative()).flatten();
	let has_marker = target_bounds.is_some();
	let marker = lit_marker_element("top-bar", target_bounds, marker_tone, window, cx);

	let tab_px = if compact { px(8.) } else { px(16.) };
	let home_has_crumb = unspaced_crumb && matches!(parts.head, Head::Lesson { .. } | Head::Talk { .. });
	let space_has_crumb = lit_space.is_some() && matches!(parts.head, Head::Lesson { .. } | Head::Talk { .. });
	let has_session_crumb = home_has_crumb || space_has_crumb;
	let home_min_w = home_has_crumb.then(|| if compact { px(116.) } else { px(180.) });
	let home_el = if home_has_crumb {
		let page_bg = cx.look().tokens.surface.page;
		let tab = top_tab(("home", "Home"), (true, has_marker), (lit_ink, tab_px), go_to(&parts.frame, Place::Home, window), cx);
		let crumb = active_crumb(parts, (lit_target_ink, page_bg), crumb_op, compact, window, cx);
		h_flex()
			.h_full()
			.items_center()
			.w_full()
			.min_w_0()
			.flex_shrink(1.)
			.when(!has_marker, |el| el.bg(page_bg))
			.child(tab)
			.children(crumb)
			.into_any_element()
	} else {
		top_tab(("home", "Home"), (home_lit, has_marker), (lit_ink, tab_px), go_to(&parts.frame, Place::Home, window), cx)
	};
	let home = wrap_lit_measure(home_lit || home_has_crumb, home_has_crumb, home_min_w, &geom, home_el);

	let room = window.use_keyed_state(ElementId::Name("top-bar:strip-room".into()), cx, |_, _| Rc::new(Cell::new(StripRoom::default()))).read(cx).clone();
	let lit_max = room.get().lit_max();
	let spaces: Vec<AnyElement> = parts
		.spaces
		.iter()
		.map(|space| {
			let lit = lit_space == Some(space.id.as_ref());
			let ink = if lit { lit_ink } else { cx.look().tokens.bar.ink };
			let max_w = if compact && has_session_crumb {
				if lit { px(120.) } else { px(56.) }
			} else if compact {
				if lit { px(180.) } else { px(108.) }
			} else {
				px(240.)
			};
			let square_only = two_lines && !lit;
			let cfg = SpaceTabCfg { lit, has_marker, ink, crumb_op, max_w, lit_max, compact, square_only, quiet_tags: has_session_crumb };
			wrap_lit_measure(lit, !lit, None, &geom, space_tab_render(parts, space, cfg, window, cx))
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
		.children(marker)
		.child(home)
		.child(spaces_strip)
		.child(plus)
		.child(drag_spacer().on_prepaint(measure(&room, |room, bounds| room.spacer = bounds.size.width)))
		.into_any_element()
}

/// Keeps every tab's ancestor element-ID path identical across lit/unlit switches so switching
/// tabs never resets the tab Key's pointer state, keyboard focus, or hover fill transition.
fn wrap_lit_measure(lit: bool, shrinkable: bool, min_w: Option<Pixels>, geom: &Rc<Cell<MarkerGeometry>>, child: AnyElement) -> AnyElement {
	let mut holder = div().relative().h_full().flex().items_center().child(child);
	holder = if !shrinkable {
		holder.flex_none()
	} else if let Some(min_w) = min_w {
		// Lit tab with a session crumb keeps its title legible while unlit spaces compress first.
		holder.min_w(min_w).flex_shrink(1.)
	} else {
		holder.min_w_0().flex_shrink(1.)
	};
	if lit {
		holder = holder
			.on_prepaint(measure(geom, |geom, bounds| geom.lit_bounds = Some(bounds)))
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

fn top_tab(
	(thing, label): (&str, &'static str),
	(lit, has_marker): (bool, bool),
	(lit_ink, pad_x): (Hsla, Pixels),
	on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fg = if lit { lit_ink } else { tokens.bar.ink };
	let words = Words::new(label, Role::Ui, fg).fixed().named("nav", thing);
	let mut key = Key::new(ctl("nav", thing), KeyKind::Bar)
		.flex_none()
		.h(tokens.size.bar_word_h())
		.px(pad_x)
		.corner(px(0.))
		.child(if lit { words.medium() } else { words })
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
	/// Collapses unlit space tabs to their colored square on narrow two-line windows (`< 860 px`).
	square_only: bool,
	/// Hides `"N new"` badges on unlit space tabs while a Study session crumb occupies the bar.
	quiet_tags: bool,
}

fn space_tab_render(parts: &FrameParts, space: &Space, cfg: SpaceTabCfg, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let menu_id = format!("space-more:{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let fill = {
		let spaces = &cx.look().tokens.spaces;
		spaces[space.color_index % spaces.len()].fill
	};
	let crumb = cfg.lit.then(|| active_crumb(parts, (cfg.ink, fill), cfg.crumb_op, cfg.compact, window, cx)).flatten();
	let tokens = &cx.look().tokens;
	let sq = if cfg.lit { square(space.color_index, cx).bg(cfg.ink) } else { square(space.color_index, cx) };
	let name = Words::new(space.name.clone(), Role::Ui, cfg.ink).fixed().named("nav", &thing).cut();
	let name = if cfg.lit { name.medium() } else { name };
	let fresh = parts.new_files.get(&space.id).copied().unwrap_or_default();
	let work_tag = (fresh > 0 && !cfg.compact && crumb.is_none() && (!cfg.quiet_tags || cfg.lit)).then(|| {
		let count = format!("{fresh} new");
		let (tag_bg, tag_fg) = if cfg.lit { (cfg.ink, fill) } else { (tokens.bar.highlight, tokens.bar.ink) };
		let tag_h = (tokens.bar_type.small.line + px(2.)).max(px(22.));
		div()
			.relative()
			.flex_none()
			.h(tag_h)
			.px(px(6.))
			.flex()
			.items_center()
			.child(pixel::notched_backdrop(tag_bg, None))
			.child(Words::new(count, Role::Small, tag_fg).fixed().named("nav", &format!("work-{}", space.id)))
	});
	let pad_x = if cfg.compact && cfg.quiet_tags && !cfg.lit {
		px(6.)
	} else if cfg.compact {
		px(8.)
	} else if cfg.quiet_tags && !cfg.lit {
		px(10.)
	} else {
		px(16.)
	};
	let word_h = tokens.size.bar_word_h();
	let on_space_click = {
		let frame = parts.frame.clone();
		let target = progress;
		move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
			frame.update(cx, |f, cx| {
				if f.place() == target {
					f.close_space_inline(cx);
				} else {
					f.go(target.clone(), cx);
				}
			});
		}
	};
	let mut tab = if cfg.square_only {
		Key::new(ctl("nav", &thing), KeyKind::Bar)
			.flex_none()
			.h(word_h)
			.px(px(10.))
			.corner(px(0.))
			.tip(space.name.clone())
			.child(sq)
			.on_click(on_space_click)
	} else {
		Key::new(ctl("nav", &thing), KeyKind::Bar)
			.h(word_h)
			.px(pad_x)
			.gap(px(8.))
			.corner(px(0.))
			.min_w_0()
			.flex_shrink(1.)
			.max_w(cfg.max_w)
			.child(sq)
			.child(div().min_w_0().flex_shrink(1.).flex().child(name))
			.children(work_tag)
			.on_click(on_space_click)
	};
	if cfg.lit && cfg.has_marker {
		tab = tab.slid(true);
	} else if cfg.lit {
		tab = tab.selected(true).fill(fill);
	}
	let show_more = (cfg.lit && crumb.is_none()) || popup::is_shown(&menu_id, cx);
	let more = space_more_control(&parts.frame, space, &menu_id, (show_more, cfg.lit, cfg.has_marker, cfg.ink, fill), window, cx);
	let right_id = menu_id.clone();
	h_flex()
		.id(ElementId::Name(format!("space-tab:{}", space.id).into()))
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
		.into_any_element()
}

fn active_crumb(parts: &FrameParts, (ink, block_bg): (Hsla, Hsla), opacity: f32, narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let inner = match &parts.head {
		Head::Lesson { lesson, .. } => Some(lesson_bar_crumb(lesson, ink, narrow, window, cx)),
		Head::Talk { ask, .. } => Some(talk_bar_crumb(ask, !parts.spaces.is_empty(), ink, narrow, window, cx)),
		Head::Deadline(info) => Some(deadline_crumb(info, ink, narrow)),
		Head::CheatSheet { deadline_id, deadline_name, .. } => Some(cheat_sheet_bar_crumb(&parts.frame, deadline_id, deadline_name, (ink, block_bg), narrow, window, cx)),
		Head::Mock { mock, .. } => Some(mock_bar_crumb(&parts.frame, mock, (ink, block_bg), narrow, window, cx)),
		_ => None,
	}?;
	Some(
		h_flex()
			.min_w_0()
			// The crumb gives way before the space's own name does.
			.flex_shrink(9999.)
			.items_center()
			.gap(px(if narrow { 8. } else { 10. }))
			.pr(px(if narrow { 8. } else { 14. }))
			.opacity(opacity)
			.child(div().flex_none().child(Words::new("›", Role::Ui, ink).fixed().named("top-bar", "crumb-sep")))
			.child(inner)
			.into_any_element(),
	)
}

fn deadline_crumb(info: &DeadlineHead, ink: Hsla, narrow: bool) -> AnyElement {
	div()
		.max_w(px(if narrow { 130. } else { 480. }))
		.min_w_0()
		.child(Words::new(info.title.clone(), Role::Ui, ink).fixed().named("head", "where").medium().cut())
		.into_any_element()
}
