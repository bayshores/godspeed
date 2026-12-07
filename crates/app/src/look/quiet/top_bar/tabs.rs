//! Top-bar navigation tabs (`Home`, space tabs, active sub-page crumbs, and marker-synced tab ink).

use std::time::Duration;

use gpui_kit::base::Interpolate as _;
use gpui_kit::base::Selectable;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, MouseButton, Pixels, SharedString, Window, div, px};

use super::menus::space_more_control;
use super::super::lesson_head::{lesson_bar_crumb, talk_bar_crumb};
use super::super::mock::mock_bar_crumb;
use crate::kit::cheat_sheet::head::cheat_sheet_bar_crumb;
use crate::kit::ctl;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::pixel;
use crate::kit::popup;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head};
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// Delay before a newly lit tab flips its ink so text switches as the sliding block arrives.
const INK_FLIP_DELAY: Duration = Duration::from_millis(110);

struct TabInkClock {
	key: SharedString,
	target_ink: Hsla,
	prev_key: Option<SharedString>,
	prev_ink: Hsla,
	changed: Option<Moment>,
}

/// Synchronizes incoming and outgoing tab ink and space squares with the sliding `.lh-lit-marker`
/// so departing pills keep readable dark ink and arriving tabs keep their real space color.
pub(super) struct TabInkTransition {
	lit_key: SharedString,
	lit_target_ink: Hsla,
	prev_key: Option<SharedString>,
	prev_ink: Hsla,
	bar_ink: Hsla,
	arrive: f32,
	depart_cover: f32,
}

impl TabInkTransition {
	pub(super) fn compute(lit_key: SharedString, lit_target_ink: Hsla, window: &mut Window, cx: &mut App) -> Self {
		let bar_ink = cx.look().tokens.bar.ink;
		let clock = window.use_keyed_state(ElementId::Name("bar-lit-ink".into()), cx, |_, _| TabInkClock {
			key: lit_key.clone(),
			target_ink: lit_target_ink,
			prev_key: None,
			prev_ink: bar_ink,
			changed: None,
		});
		if clock.read(cx).key != lit_key {
			clock.update(cx, |state, cx| {
				state.prev_key = Some(state.key.clone());
				state.prev_ink = state.target_ink;
				state.key = lit_key.clone();
				state.target_ink = lit_target_ink;
				state.changed = Some(Moment::now(cx));
			});
		}
		let state = clock.read(cx);
		let (prev_key, prev_ink, changed) = (state.prev_key.clone(), state.prev_ink, state.changed);
		let (arrive, depart_cover) = match changed {
			Some(at) => {
				let enter = cx.look().moves.hover.enter;
				let arrive = at.at(enter, INK_FLIP_DELAY, Travel::Tone, window, cx);
				let depart = at.at(enter, Duration::ZERO, Travel::Tone, window, cx);
				(arrive, 1. - depart)
			}
			None => (1., 0.),
		};
		Self { lit_key, lit_target_ink, prev_key, prev_ink, bar_ink, arrive, depart_cover }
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
}

pub(super) fn top_tab(
	(thing, label): (&str, &'static str),
	(lit, has_marker): (bool, bool),
	(fg, pad_x): (Hsla, Pixels),
	on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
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

pub(super) struct SpaceTabCfg {
	pub(super) lit: bool,
	pub(super) has_marker: bool,
	pub(super) ink: Hsla,
	/// How covered by the sliding marker this tab currently is (`0.0..=1.0`).
	pub(super) covered: f32,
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
}

pub(super) fn space_tab_render(parts: &FrameParts, space: &Space, cfg: SpaceTabCfg, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let menu_id = format!("space-more:{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let fill = {
		let spaces = &cx.look().tokens.spaces;
		spaces[space.color_index % spaces.len()].fill
	};
	let crumb = cfg.lit.then(|| active_crumb(parts, (cfg.ink, fill), cfg.crumb_op, cfg.compact, window, cx)).flatten();
	let tokens = &cx.look().tokens;
	// Drive the colored square from actual marker coverage (`fill -> on_space`) so arriving tabs keep
	// their true space color instead of bleaching white, and departing tabs stay dark on the pill.
	let sq = square(space.color_index, cx).bg(fill.interpolate(&tokens.text.on_space, cfg.covered));
	let name = Words::new(space.name.clone(), Role::Ui, cfg.ink).fixed().named("nav", &thing).cut();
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
		.when(!cfg.lit, |el| el.when_some(cfg.min_w, |el, min| el.min_w(min)).when(cfg.min_w.is_none(), |el| el.min_w_0()).flex_shrink(1.).max_w(cfg.max_w))
		.on_mouse_down(MouseButton::Right, move |_, window, cx| {
			cx.stop_propagation();
			let _ = popup::open(&right_id, window, cx);
		})
		.child(tab)
		.children(crumb)
		.child(more)
		.into_any_element()
}

pub(super) fn active_crumb(parts: &FrameParts, (ink, block_bg): (Hsla, Hsla), opacity: f32, narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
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
