//! Top-bar navigation tabs (`Home`, space tabs, active sub-page crumbs, and marker-synced tab ink).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Hsla, MouseButton, Pixels, SharedString, Window, div, px};

use super::menus::space_more_control;
use super::super::lesson_head::lesson_bar_crumb;
use super::super::mock::mock_bar_crumb;
use crate::kit::cheat_sheet::head::cheat_sheet_bar_crumb;
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel;
use crate::kit::popup;
use crate::kit::words::{Role, TipPlace, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head};
use crate::look::tokens::BAR_MORE_W;
use crate::motion::fill::MarkerGeometry;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

pub(super) type TabBoundsMap = Rc<RefCell<HashMap<SharedString, TabMeasure>>>;

/// Measured window bounds for one top-bar tab, plus whether its 28 px `⋮` button was mounted.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct TabMeasure {
	pub(super) bounds: Bounds<Pixels>,
	pub(super) has_more: bool,
}

/// Updates `geom.lit_bounds` for the current frame and returns any host-relative departing bounds
/// override so frame 0 of a tab switch starts flush with the departing tab's post-kebab edge.
pub(super) fn resolve_marker_bounds(
	(any_lit, switched, lit_will_have_more): (bool, bool, bool),
	lit_key: &SharedString,
	prev_key: Option<&SharedString>,
	geom: &Rc<Cell<MarkerGeometry>>,
	tab_bounds: &TabBoundsMap,
) -> Option<Bounds<Pixels>> {
	if !any_lit {
		if geom.get().lit_bounds.is_some() {
			let mut cleared = geom.get();
			cleared.lit_bounds = None;
			geom.set(cleared);
		}
		return None;
	}
	if switched {
		let map = tab_bounds.borrow();
		let prev_m = prev_key.and_then(|k| map.get(k).copied());
		let target_m = map.get(lit_key).copied();
		let (predicted_target, predicted_depart) = predict_transition_bounds(prev_m, target_m, lit_will_have_more);
		if let Some(known) = predicted_target {
			let mut next = geom.get();
			next.lit_bounds = Some(known);
			geom.set(next);
		}
		return predicted_depart.and_then(|b| geom.get().relative_of(b));
	}
	if geom.get().lit_bounds.is_none()
		&& let Some(known) = tab_bounds.borrow().get(lit_key).copied()
	{
		let mut next = geom.get();
		next.lit_bounds = Some(known.bounds);
		geom.set(next);
	}
	None
}

/// Predicts frame-0 `(target, depart_from)` window bounds before prepaint runs, accounting for a
/// departing space tab dropping its 28 px `⋮` button and an arriving space tab gaining one.
pub(super) fn predict_transition_bounds(
	prev: Option<TabMeasure>,
	target: Option<TabMeasure>,
	will_have_more: bool,
) -> (Option<Bounds<Pixels>>, Option<Bounds<Pixels>>) {
	let target_gains_more = will_have_more && target.is_some_and(|t| !t.has_more);
	let prev_drops_more = prev.is_some_and(|p| p.has_more);
	let target_bounds = target.map(|t| {
		let mut b = t.bounds;
		if target_gains_more {
			b.size.width += px(BAR_MORE_W);
		}
		if prev_drops_more && prev.is_some_and(|p| p.bounds.origin.x < t.bounds.origin.x) {
			b.origin.x -= px(BAR_MORE_W);
		}
		b
	});
	let depart_bounds = prev.map(|p| {
		let mut b = p.bounds;
		if prev_drops_more {
			b.size.width = (b.size.width - px(BAR_MORE_W)).max(px(0.));
		}
		if target_gains_more && target.is_some_and(|t| t.bounds.origin.x < p.bounds.origin.x) {
			b.origin.x += px(BAR_MORE_W);
		}
		b
	});
	(target_bounds, depart_bounds)
}

#[derive(Clone)]
pub(super) struct TabInkClock {
	pub(super) key: SharedString,
	pub(super) target_ink: Hsla,
	pub(super) prev_key: Option<SharedString>,
	pub(super) prev_ink: Hsla,
}

/// Updates the top bar's active-tab memory, returning `(switched, state_after)`.
pub(super) fn sync_tab_clock(lit_key: SharedString, lit_target_ink: Hsla, window: &mut Window, cx: &mut App) -> (bool, TabInkClock) {
	let bar_ink = cx.look().tokens.bar.ink;
	let clock = window.use_keyed_state(ElementId::Name("bar-lit-ink".into()), cx, |_, _| TabInkClock {
		key: lit_key.clone(),
		target_ink: lit_target_ink,
		prev_key: None,
		prev_ink: bar_ink,
	});
	let switched = clock.read(cx).key != lit_key;
	if switched {
		clock.update(cx, |state, _| {
			state.prev_key = Some(state.key.clone());
			state.prev_ink = state.target_ink;
			state.key = lit_key;
			state.target_ink = lit_target_ink;
		});
	} else if clock.read(cx).target_ink != lit_target_ink {
		clock.update(cx, |state, _| state.target_ink = lit_target_ink);
	}
	(switched, clock.read(cx).clone())
}

/// Synchronizes incoming and outgoing tab ink, space squares, and `⋮` visibility directly from the
/// sliding `.lh-lit-marker`'s actual progress `0.0..=1.0`.
pub(super) struct TabInkTransition {
	lit_key: SharedString,
	lit_target_ink: Hsla,
	prev_key: Option<SharedString>,
	prev_ink: Hsla,
	bar_ink: Hsla,
	arrive: f32,
	depart_cover: f32,
	more_op: f32,
}

impl TabInkTransition {
	pub(super) fn from_progress(clock: TabInkClock, progress: f32, cx: &App) -> Self {
		let p = progress.clamp(0., 1.);
		let bar_ink = cx.look().tokens.bar.ink;
		// Departing tab clears its dark ink early as the pill leaves it; arriving tab flips to dark
		// ink once the pill covers it (~65% slide progress, before 90 ms); `⋮` fades in last once
		// the pill's right edge reaches the 28 px kebab slot.
		let depart_cover = (1. - p * 2.5).clamp(0., 1.);
		let arrive = ((p - 0.25) / 0.40).clamp(0., 1.);
		let more_op = ((p - 0.75) / 0.25).clamp(0., 1.);
		Self {
			lit_key: clock.key,
			lit_target_ink: clock.target_ink,
			prev_key: clock.prev_key,
			prev_ink: clock.prev_ink,
			bar_ink,
			arrive,
			depart_cover,
			more_op,
		}
	}

	pub(super) fn for_tab(&self, tab_key: &str) -> (Hsla, f32) {
		if tab_key == self.lit_key.as_ref() {
			(self.bar_ink.interpolate(&self.lit_target_ink, self.arrive), self.arrive)
		} else if self.prev_key.as_deref() == Some(tab_key) && self.depart_cover > 0.001 {
			(self.bar_ink.interpolate(&self.prev_ink, self.depart_cover), self.depart_cover)
		} else {
			(self.bar_ink, 0.)
		}
	}

	pub(super) fn more_opacity(&self) -> f32 {
		self.more_op
	}
}

pub(super) fn top_tab(
	(thing, label): (&str, &'static str),
	(lit, has_marker, has_crumb): (bool, bool, bool),
	(fg, pad_x): (Hsla, Pixels),
	on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = Words::new(label, Role::Ui, fg).fixed().named("nav", thing);
	let mut key = Key::new(ctl("nav", thing), KeyKind::Bar)
		.flex_none()
		.h(tokens.size.bar_word_h())
		.pl(pad_x)
		.pr(if lit && has_crumb { px(8.) } else { pad_x })
		.corner(px(0.))
		.child(if lit { words.medium() } else { words })
		.on_click(on_click);
	if lit {
		key = key.on_lit(fg, tokens.surface.page);
		if !has_crumb {
			key = key.slid(true);
		}
	}
	if lit && !has_marker && !has_crumb {
		return div().flex_none().h_full().bg(tokens.surface.page).flex().items_center().child(key).into_any_element();
	}
	key.into_any_element()
}

pub(super) struct SpaceTabCfg {
	pub(super) lit: bool,
	pub(super) has_marker: bool,
	pub(super) ink: Hsla,
	/// How covered by the sliding marker this tab currently is (`0.0..=1.0`).
	pub(super) covered: f32,
	/// Visibility of the lit space's `⋮` button (`0.0..=1.0`), fading in as the pill reaches it.
	pub(super) more_op: f32,
	pub(super) crumb_op: f32,
	pub(super) max_w: Pixels,
	/// Minimum readable width for an unlit labeled tab so narrow bars scroll instead of crushing to `■ ...`.
	pub(super) min_w: Option<Pixels>,
	/// The room the strip has, which the lit tab and its crumb never pass.
	pub(super) lit_max: Option<Pixels>,
	pub(super) compact: bool,
	/// Collapses unlit space tabs to their colored square on narrow two-line windows (`< 860 px`).
	pub(super) square_only: bool,
	/// Hides `"N New"` badges on unlit space tabs while a Study session crumb occupies the bar.
	pub(super) quiet_tags: bool,
	/// Shows the `› <chat title> ⋮` crumb inside the lit tab for `SavedLesson` (narrow `< TWO_COL_AT` only).
	pub(super) show_lesson_crumb: bool,
}

pub(super) fn space_tab_render(parts: &FrameParts, space: &Space, cfg: SpaceTabCfg, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let menu_id = format!("space-more:{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let fill = {
		let spaces = &cx.look().tokens.spaces;
		spaces[space.color_index % spaces.len()].fill
	};
	let crumb = cfg.lit.then(|| active_crumb(parts, (cfg.ink, fill), cfg.crumb_op, (cfg.compact, cfg.show_lesson_crumb), window, cx)).flatten();
	let tokens = &cx.look().tokens;
	// Drive the colored square from actual marker coverage (`fill -> on_space`) so arriving tabs keep
	// their true space color instead of bleaching white, and departing tabs stay dark on the pill.
	let sq = square(space.color_index, cx).bg(fill.interpolate(&tokens.text.on_space, cfg.covered));
	let name = Words::new(space.name.clone(), Role::Ui, cfg.ink).fixed().named("nav", &thing).cut().publish_cut();
	let name = if cfg.lit { name.medium() } else { name };
	let fresh = parts.new_files.get(&space.id).copied().unwrap_or_default();
	let work_tag = (fresh > 0 && !cfg.compact && crumb.is_none() && (!cfg.quiet_tags || cfg.lit)).then(|| {
		let count = format!("{fresh} New");
		let (tag_bg, tag_fg) = if cfg.covered > 0.5 { (cfg.ink, fill) } else { (tokens.bar.highlight, tokens.bar.ink) };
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
			.pl(pad_x)
			.pr(if cfg.lit && crumb.is_some() { px(8.) } else { pad_x })
			.gap(px(8.))
			.corner(px(0.))
			.min_w_0()
			.flex_shrink(1.)
			.max_w(cfg.max_w)
			.cut_tip(space.name.clone(), format!("nav:{thing}"), TipPlace::BelowBarAuto)
			.child(sq)
			.child(div().min_w_0().flex_shrink(1.).flex().child(name))
			.children(work_tag)
			.on_click(on_space_click)
	};
	if cfg.lit {
		tab = tab.on_lit(cfg.ink, fill);
		if crumb.is_none() {
			tab = tab.slid(true);
		}
	}
	let show_more = (cfg.lit && crumb.is_none()) || popup::is_shown(&menu_id, cx);
	let more = space_more_control(&parts.frame, space, &menu_id, (show_more, cfg.lit, cfg.has_marker, cfg.ink, fill, cfg.more_op), window, cx);
	let right_id = menu_id.clone();
	h_flex()
		.id(ElementId::Name(format!("space-tab:{}", space.id).into()))
		.h_full()
		.items_center()
		.when(cfg.lit && !cfg.has_marker, |el| el.bg(fill))
		// Never wider than the strip, so one lit tab and its crumb never make the strip scroll.
		.when(cfg.lit, |el| el.flex_none().when_some(cfg.lit_max, |el, max| el.max_w(max)))
		.when(!cfg.lit && cfg.square_only, |el| el.flex_none())
		.when(!cfg.lit && !cfg.square_only, |el| el.when_some(cfg.min_w, |el, min| el.min_w(min)).when(cfg.min_w.is_none(), |el| el.min_w_0()).flex_shrink(1.).max_w(cfg.max_w))
		.on_mouse_down(MouseButton::Right, move |_, window, cx| {
			cx.stop_propagation();
			let _ = popup::open(&right_id, window, cx);
		})
		.child(tab)
		.children(crumb)
		.child(more)
		.into_any_element()
}

pub(super) fn active_crumb(
	parts: &FrameParts,
	(ink, bg): (Hsla, Hsla),
	opacity: f32,
	(narrow, show_lesson_crumb): (bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> Option<AnyElement> {
	let has_more = show_lesson_crumb && matches!(parts.head, Head::Lesson { .. });
	let inner = match &parts.head {
		Head::Lesson { lesson, .. } if show_lesson_crumb => Some(lesson_bar_crumb(lesson, (ink, bg), narrow, window, cx)),
		Head::Deadline(info) => Some(deadline_crumb(info, ink, narrow)),
		Head::CheatSheet { deadline_id, deadline_name, .. } => Some(cheat_sheet_bar_crumb(&parts.frame, deadline_id, deadline_name, (ink, bg), narrow, window, cx)),
		Head::Mock { mock, .. } => Some(mock_bar_crumb(&parts.frame, mock, (ink, bg), narrow, window, cx)),
		_ => None,
	}?;
	Some(
		h_flex()
			.min_w_0()
			// The crumb gives way before the space's own name does.
			.flex_shrink(9999.)
			.items_center()
			.pl(px(6.))
			.gap(px(6.))
			.when(!has_more, |el| el.pr(px(if narrow { 8. } else { 14. })))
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
		.pl(px(8.))
		.child(Words::new(info.title.clone(), Role::Ui, ink).fixed().named("head", "where").medium().cut().in_bar())
		.into_any_element()
}
